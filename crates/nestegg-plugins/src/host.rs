use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nestegg_core::{Action, Applied, Book, Ctx, Event, ImportRow};
use rquickjs::{Context, Function, Runtime};
use serde::Serialize;
use serde_json::{Value, json};

use crate::manifest::Manifest;
use crate::{Error, Result};

const PRELUDE: &str = include_str!("prelude.js");
const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
const STACK_LIMIT: usize = 1024 * 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Collection where the host keeps notes about a plugin's data, such as its
/// data version. Plugins can read it but not change it.
const META: &str = "_nestegg";
const DATA_VERSION: &str = "data_version";
/// Guards against plugins that keep triggering each other.
const MAX_EVENTS_PER_REQUEST: usize = 10_000;

/// State the host functions share with the host.
struct Shared {
    book: RefCell<Book>,
    queue: RefCell<VecDeque<Event>>,
    group: RefCell<Option<String>>,
    logs: RefCell<Vec<String>>,
    /// Changes saved to the book; tells callers whether a request wrote.
    writes: Cell<u64>,
}

impl Shared {
    fn ctx_for(&self, actor: String) -> Ctx {
        Ctx {
            actor,
            group_id: self.group.borrow().clone(),
            dry_run: false,
        }
    }

    fn apply(&self, ctx: &Ctx, action: Action) -> nestegg_core::Result<Applied> {
        let applied = self.book.borrow_mut().apply(ctx, action)?;
        if !applied.dry_run {
            self.writes.set(self.writes.get() + 1);
        }
        self.queue
            .borrow_mut()
            .extend(applied.events.iter().cloned());
        Ok(applied)
    }
}

pub struct LoadedPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    js: Option<Js>,
}

/// A plugin's script runtime. Plugins with only a UI have none.
struct Js {
    // Field order matters: the context must drop before its runtime.
    context: Context,
    _runtime: Runtime,
    deadline: Rc<Cell<Instant>>,
}

/// A problem with one plugin. Other plugins keep working.
#[derive(Serialize, Debug, Clone)]
pub struct PluginProblem {
    pub plugin_id: String,
    pub message: String,
}

#[derive(Serialize, Debug)]
pub struct Outcome<T> {
    pub result: T,
    /// Whether anything was saved, by the request or by plugins reacting to it.
    pub changed: bool,
    /// A dry run: the request and plugins' reactions ran, then were rolled back.
    /// Change ids in the result do not exist.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// Errors from plugins reacting to events. The request itself succeeded.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plugin_errors: Vec<PluginProblem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<String>,
}

pub struct Host {
    shared: Rc<Shared>,
    plugins: Vec<LoadedPlugin>,
    /// Plugins that failed to load.
    pub problems: Vec<PluginProblem>,
    /// Installed plugins that are turned off: not loaded, but listed.
    pub turned_off: Vec<Manifest>,
    writes_at_begin: u64,
}

impl Host {
    /// Load every plugin in `plugins_dir` except the ids in `off`. A plugin
    /// that fails to load is recorded in `problems` and skipped.
    pub fn load(book: Book, plugins_dir: &Path, off: &BTreeSet<String>) -> Result<Self> {
        let shared = Rc::new(Shared {
            book: RefCell::new(book),
            queue: RefCell::new(VecDeque::new()),
            group: RefCell::new(None),
            logs: RefCell::new(Vec::new()),
            writes: Cell::new(0),
        });
        let mut host = Host {
            shared,
            plugins: Vec::new(),
            problems: Vec::new(),
            turned_off: Vec::new(),
            writes_at_begin: 0,
        };
        host.reload(plugins_dir, off)?;
        Ok(host)
    }

    /// Drop every loaded plugin and load `plugins_dir` again, e.g. after files
    /// change. The book is kept.
    pub fn reload(&mut self, plugins_dir: &Path, off: &BTreeSet<String>) -> Result<()> {
        self.plugins.clear();
        self.problems.clear();
        self.turned_off.clear();
        let host = self;
        let mut dirs: Vec<PathBuf> = match std::fs::read_dir(plugins_dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.join("manifest.json").is_file())
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        dirs.sort();
        for dir in dirs {
            let fallback_id = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if off.contains(&fallback_id) {
                host.turned_off
                    .push(read_manifest_loosely(&dir, &fallback_id));
                continue;
            }
            match host.load_one(&dir) {
                Ok(m) => host.plugins.push(m),
                Err(e) => host.problems.push(PluginProblem {
                    plugin_id: fallback_id,
                    message: e.to_string(),
                }),
            }
        }
        host.build_interfaces()?;
        Ok(())
    }

    /// Rebuild every `i_<interface>` view from the loaded plugins: one row set
    /// per provider, combined, with a `source` column naming the plugin.
    fn build_interfaces(&mut self) -> Result<()> {
        let mut names: Vec<String> = self
            .plugins
            .iter()
            .flat_map(|m| m.manifest.provides.keys().chain(m.manifest.uses.keys()))
            .cloned()
            .collect();
        names.sort();
        names.dedup();

        let mut book = self.shared.book.borrow_mut();
        // Drop interface views nothing provides or uses any more; the rest
        // are rebuilt below.
        for v in book.published_views()? {
            if v.strip_prefix("i_")
                .is_some_and(|iface| !names.iter().any(|n| n == iface))
            {
                book.drop_view(&v)?;
            }
        }

        for iface in &names {
            // Columns: what consumers need, else what the first provider has.
            let mut columns: Vec<String> = Vec::new();
            for m in &self.plugins {
                for c in m.manifest.uses.get(iface).into_iter().flatten() {
                    if c == "source" {
                        self.problems.push(PluginProblem {
                            plugin_id: m.manifest.id.clone(),
                            message: format!(
                                "uses '{iface}' with a column named source, which i_{iface} keeps for the id of the plugin that provided each row; rename the column"
                            ),
                        });
                    } else if !columns.contains(c) {
                        columns.push(c.clone());
                    }
                }
            }
            let providers: Vec<(String, String)> = self
                .plugins
                .iter()
                .filter_map(|m| {
                    m.manifest
                        .provides
                        .get(iface)
                        .map(|v| (m.manifest.id.clone(), m.manifest.view_name(v)))
                })
                .collect();
            if columns.is_empty()
                && let Some((_, view)) = providers.first()
            {
                columns = book.columns_of(view)?;
                columns.retain(|c| c != "source");
            }

            let mut selects = Vec::new();
            for (plugin_id, view) in &providers {
                let have = book.columns_of(view)?;
                let missing: Vec<&String> = columns.iter().filter(|c| !have.contains(c)).collect();
                if !missing.is_empty() {
                    self.problems.push(PluginProblem {
                        plugin_id: plugin_id.clone(),
                        message: format!(
                            "provides '{iface}' but view {view} lacks columns {missing:?}; it is left out of i_{iface}"
                        ),
                    });
                    continue;
                }
                selects.push(format!(
                    "SELECT '{plugin_id}' AS source, {} FROM {view}",
                    columns.join(", ")
                ));
            }
            let sql = if selects.is_empty() {
                let nulls: Vec<String> = columns.iter().map(|c| format!("NULL AS {c}")).collect();
                let mut cols = vec!["NULL AS source".to_string()];
                cols.extend(nulls);
                format!("SELECT {} WHERE 0", cols.join(", "))
            } else {
                selects.join(" UNION ALL ")
            };
            book.publish_view(&format!("i_{iface}"), &sql)?;
        }
        Ok(())
    }

    fn load_one(&mut self, dir: &Path) -> Result<LoadedPlugin> {
        let manifest: Manifest =
            serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json"))?)
                .map_err(|e| Error::Plugin(format!("manifest.json: {e}")))?;
        let problems = manifest.problems();
        if !problems.is_empty() {
            return Err(Error::Plugin(problems.join("; ")));
        }
        if self.plugins.iter().any(|m| m.manifest.id == manifest.id) {
            return Err(Error::Plugin(format!(
                "duplicate plugin id '{}'",
                manifest.id
            )));
        }
        let entry = manifest
            .entry
            .clone()
            .or_else(|| dir.join("main.js").is_file().then(|| "main.js".to_string()));
        if let Some(ui) = &manifest.ui
            && !dir.join(ui).is_file()
        {
            return Err(Error::Plugin(format!("ui file '{ui}' not found")));
        }
        // A plugin can also be only data: views it shares with other plugins.
        if entry.is_none() && manifest.ui.is_none() && manifest.views.is_empty() {
            return Err(Error::Plugin(
                "plugin has no main.js, ui or views, so it does nothing".into(),
            ));
        }
        let js = match entry {
            Some(entry) => {
                let source = std::fs::read_to_string(dir.join(&entry))
                    .map_err(|e| Error::Plugin(format!("{entry}: {e}")))?;
                Some(self.start_js(&manifest, &entry, &source)?)
            }
            None => None,
        };

        for (name, select) in &manifest.views {
            // "file.sql" (a name ending in .sql) reads the SELECT from the plugin folder.
            let select =
                if select.trim_end().ends_with(".sql") && !select.contains(char::is_whitespace) {
                    let file = dir.join(select.trim());
                    if !file.starts_with(dir) || select.contains("..") {
                        return Err(Error::Plugin(format!(
                            "view '{name}': {select} must be inside the plugin folder"
                        )));
                    }
                    std::fs::read_to_string(&file)
                        .map_err(|e| Error::Plugin(format!("view '{name}': {select}: {e}")))?
                } else {
                    select.clone()
                };
            let select = &select;
            self.shared
                .book
                .borrow_mut()
                .publish_view(&manifest.view_name(name), select)
                .map_err(|e| Error::Plugin(format!("view '{name}': {e}")))?;
        }

        self.migrate(&manifest, js.as_ref())?;

        Ok(LoadedPlugin {
            manifest,
            dir: dir.to_path_buf(),
            js,
        })
    }

    /// Bring the plugin's stored documents up to its manifest's
    /// `data_version` with its `plugin.migrate(from, to)`, as one undo group.
    /// If it fails, nothing is changed and the plugin doesn't load. A new
    /// install with no data just records the version.
    fn migrate(&self, manifest: &Manifest, js: Option<&Js>) -> Result<()> {
        let id = &manifest.id;
        let to = manifest.data_version;
        let (stored, has_data) = {
            let book = self.shared.book.borrow();
            let stored = book
                .plugin_data_get(id, META, DATA_VERSION)?
                .and_then(|v| v.as_u64());
            (stored, book.plugin_has_data(id)?)
        };
        let from = match stored {
            Some(v) => u32::try_from(v).unwrap_or(u32::MAX),
            None if to == 0 => return Ok(()),
            // Nothing stored yet: start at this version.
            None if !has_data => return self.record_data_version(id, to, &new_group()),
            // Data from before plugins had data versions.
            None => 0,
        };
        if from == to {
            return Ok(());
        }
        if from > to {
            return Err(Error::Plugin(format!(
                "its data is version {from}, newer than this copy of the plugin handles ({to}); install the newer version of the plugin"
            )));
        }
        let Some(js) = js else {
            return Err(Error::Plugin(format!(
                "its data is version {from} and the manifest's data_version is {to}, but it has no main.js with plugin.migrate"
            )));
        };
        let group = format!("migrate-{id}-{from}-to-{to}-{}", new_group());
        self.shared.book.borrow_mut().begin_unit()?;
        *self.shared.group.borrow_mut() = Some(group.clone());
        let out = run_js(js, id, "migrate", json!({ "from": from, "to": to }))
            .and_then(|_| self.record_data_version(id, to, &group));
        *self.shared.group.borrow_mut() = None;
        // Nothing reacts to a migration's changes: other plugins may not be
        // loaded yet.
        self.shared.queue.borrow_mut().clear();
        self.shared.book.borrow_mut().end_unit(out.is_ok())?;
        out.map_err(|e| {
            Error::Plugin(format!(
                "upgrading its data from version {from} to {to} failed, so nothing was changed: {e}"
            ))
        })
    }

    fn record_data_version(&self, plugin_id: &str, version: u32, group: &str) -> Result<()> {
        let ctx = Ctx {
            actor: format!("plugin:{plugin_id}"),
            group_id: Some(group.to_string()),
            dry_run: false,
        };
        self.shared.apply(
            &ctx,
            Action::PluginDataPut {
                plugin_id: plugin_id.to_string(),
                collection: META.into(),
                key: DATA_VERSION.into(),
                value: json!(version),
            },
        )?;
        Ok(())
    }

    fn start_js(&self, manifest: &Manifest, entry: &str, source: &str) -> Result<Js> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(STACK_LIMIT);
        let deadline = Rc::new(Cell::new(Instant::now() + CALL_TIMEOUT));
        {
            let deadline = deadline.clone();
            runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline.get())));
        }
        let context = Context::full(&runtime)?;
        deadline.set(Instant::now() + CALL_TIMEOUT);
        let plugin_id = manifest.id.clone();
        let allowed = manifest.permissions.actions.clone();
        let shared = self.shared.clone();
        context.with(|ctx| -> Result<()> {
            let g = ctx.globals();
            {
                let s = shared.clone();
                g.set(
                    "__ne_query",
                    Function::new(ctx.clone(), move |sql: String| {
                        reply(
                            s.book
                                .borrow_mut()
                                .query_views_only(&sql)
                                .map(|r| json!(r.rows)),
                        )
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_action",
                    Function::new(ctx.clone(), move |name: String, args: String| {
                        reply(plugin_action(&s, &id, &allowed, &name, &args))
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_db_get",
                    Function::new(ctx.clone(), move |c: String, k: String| {
                        reply(
                            s.book
                                .borrow()
                                .plugin_data_get(&id, &c, &k)
                                .map(|v| json!(v)),
                        )
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_db_list",
                    Function::new(ctx.clone(), move |c: String| {
                        reply(s.book.borrow().plugin_data_list(&id, &c).map(|rows| {
                            json!(
                                rows.into_iter()
                                    .map(|(key, value)| json!({ "key": key, "value": value }))
                                    .collect::<Vec<_>>()
                            )
                        }))
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_db_put",
                    Function::new(ctx.clone(), move |c: String, k: String, v: String| {
                        if let Err(e) = own_collection(&c) {
                            return reply(Err(e));
                        }
                        reply(
                            serde_json::from_str::<Value>(&v)
                                .map_err(Into::into)
                                .and_then(|value| {
                                    s.apply(
                                        &s.ctx_for(format!("plugin:{id}")),
                                        Action::PluginDataPut {
                                            plugin_id: id.clone(),
                                            collection: c,
                                            key: k,
                                            value,
                                        },
                                    )
                                    .map(|_| Value::Null)
                                }),
                        )
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_db_delete",
                    Function::new(ctx.clone(), move |c: String, k: String| {
                        if let Err(e) = own_collection(&c) {
                            return reply(Err(e));
                        }
                        reply(
                            s.apply(
                                &s.ctx_for(format!("plugin:{id}")),
                                Action::PluginDataDelete {
                                    plugin_id: id.clone(),
                                    collection: c,
                                    key: k,
                                },
                            )
                            .map(|_| Value::Null),
                        )
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                let id = plugin_id.clone();
                g.set(
                    "__ne_log",
                    Function::new(ctx.clone(), move |msg: String| {
                        s.logs.borrow_mut().push(format!("[{id}] {msg}"));
                    })?,
                )?;
            }
            eval(&ctx, PRELUDE, "prelude")?;
            eval(&ctx, source, entry)?;
            Ok(())
        })?;
        Ok(Js {
            context,
            _runtime: runtime,
            deadline,
        })
    }

    pub fn plugins(&self) -> impl Iterator<Item = &LoadedPlugin> {
        self.plugins.iter()
    }

    /// Direct access to the book, e.g. for queries and undo.
    pub fn book(&self) -> std::cell::RefMut<'_, Book> {
        self.shared.book.borrow_mut()
    }

    /// Apply an action, then let plugins react to what happened. Everything
    /// done in one request shares a group, so it undoes together.
    pub fn apply(&mut self, ctx: Ctx, action: Action) -> Result<Outcome<Applied>> {
        let whole = matches!(action, Action::ImportRows { .. });
        self.request(ctx, whole, |h, ctx| Ok(h.shared.apply(ctx, action)?))
    }

    /// Run a plugin command, e.g. the review queue's `approve`.
    pub fn command(
        &mut self,
        ctx: Ctx,
        plugin_id: &str,
        command: &str,
        args: Value,
    ) -> Result<Outcome<Value>> {
        self.request(ctx, false, |h, _| {
            let i = h.find(plugin_id)?;
            h.call(i, "command", json!({ "command": command, "args": args }))
        })
    }

    /// Run one request: give it a group, deliver the events it causes, and for
    /// a dry run, roll back everything at the end, plugins' reactions included.
    ///
    /// With `whole`, the request and the reactions are saved together at the
    /// end, or not at all when the request fails or the book can't be written. A
    /// plugin that fails to react is only reported: a broken one must not keep
    /// people from importing.
    fn request<T>(
        &mut self,
        ctx: Ctx,
        whole: bool,
        f: impl FnOnce(&mut Self, &Ctx) -> Result<T>,
    ) -> Result<Outcome<T>> {
        let mut ctx = with_group(ctx);
        let preview = std::mem::take(&mut ctx.dry_run);
        let unit = preview || whole;
        if unit {
            self.shared.book.borrow_mut().begin_unit()?;
        }
        self.begin(&ctx);
        let out = f(self, &ctx).map(|r| self.finish(r));
        *self.shared.group.borrow_mut() = None;
        let ended = if unit {
            let keep = !preview && out.is_ok();
            self.shared.book.borrow_mut().end_unit(keep)
        } else {
            Ok(())
        };
        let mut out = out?;
        ended?;
        if preview {
            out.dry_run = true;
            out.changed = false;
        }
        Ok(out)
    }

    /// Parse a file with a parser plugin and import the rows into an account.
    pub fn import_file(
        &mut self,
        ctx: Ctx,
        account_id: i64,
        parser: &str,
        file_name: &str,
        text: &str,
        mut options: Value,
    ) -> Result<Outcome<Applied>> {
        self.request(ctx, true, |h, ctx| {
            let i = h.find(parser)?;
            if !h.plugins[i].manifest.kinds.iter().any(|k| k == "parser") {
                return Err(Error::Plugin(format!("'{parser}' is not a parser plugin")));
            }
            if let Some(o) = options.as_object_mut() {
                o.insert("account_id".into(), json!(account_id));
                o.insert("file_name".into(), json!(file_name));
            }
            let rows = h.call(i, "parse", json!({ "text": text, "options": options }))?;
            let rows: Vec<ImportRow> = serde_json::from_value(rows)
                .map_err(|e| Error::Plugin(format!("{parser}: parse() returned bad rows: {e}")))?;
            let action = Action::ImportRows {
                account_id,
                file_name: file_name.to_string(),
                parser: parser.to_string(),
                rows,
            };
            Ok(h.shared.apply(ctx, action)?)
        })
    }

    /// A read-only query on behalf of a plugin (e.g. its UI): views only.
    pub fn plugin_query(&mut self, plugin_id: &str, sql: &str) -> Result<Value> {
        self.find(plugin_id)?;
        let rows = self.shared.book.borrow_mut().query_views_only(sql)?.rows;
        Ok(json!(rows))
    }

    /// An action on behalf of a plugin (e.g. its UI), checked against the
    /// plugin's permissions. Plugins then react to the events as usual.
    pub fn plugin_action(&mut self, plugin_id: &str, action: Action) -> Result<Outcome<Applied>> {
        self.require(plugin_id, action.name())?;
        self.apply(Ctx::new(format!("plugin:{plugin_id}")), action)
    }

    /// Fail unless `plugin_id` is loaded and lists `action` in its permissions.
    pub fn require(&self, plugin_id: &str, action: &str) -> Result<()> {
        let i = self.find(plugin_id)?;
        if self.plugins[i]
            .manifest
            .permissions
            .actions
            .iter()
            .any(|a| a == action)
        {
            Ok(())
        } else {
            Err(Error::Plugin(format!(
                "plugin '{plugin_id}' has no permission for '{action}'; add it to permissions.actions in manifest.json"
            )))
        }
    }

    /// Names of the commands a plugin defines on `plugin.commands`.
    pub fn commands(&self, plugin_id: &str) -> Vec<String> {
        let Some(i) = self.plugins.iter().position(|m| m.manifest.id == plugin_id) else {
            return Vec::new();
        };
        if self.plugins[i].js.is_none() {
            return Vec::new();
        }
        self.call(i, "commands", json!({}))
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn get(&self, plugin_id: &str) -> Option<&LoadedPlugin> {
        self.plugins.iter().find(|m| m.manifest.id == plugin_id)
    }

    fn begin(&mut self, ctx: &Ctx) {
        self.writes_at_begin = self.shared.writes.get();
        *self.shared.group.borrow_mut() = ctx.group_id.clone();
        self.shared.queue.borrow_mut().clear();
        self.shared.logs.borrow_mut().clear();
    }

    /// Deliver queued events to subscribed plugins until none are left.
    fn finish<T>(&mut self, result: T) -> Outcome<T> {
        let mut plugin_errors = Vec::new();
        let mut delivered = 0usize;
        loop {
            let Some(event) = self.shared.queue.borrow_mut().pop_front() else {
                break;
            };
            delivered += 1;
            if delivered > MAX_EVENTS_PER_REQUEST {
                plugin_errors.push(PluginProblem {
                    plugin_id: "host".into(),
                    message: format!("stopped after {MAX_EVENTS_PER_REQUEST} events; plugins may be triggering each other"),
                });
                self.shared.queue.borrow_mut().clear();
                break;
            }
            for i in 0..self.plugins.len() {
                if !self.plugins[i].manifest.events.contains(&event.name) {
                    continue;
                }
                let args = json!({ "name": event.name, "payload": event.payload });
                if let Err(e) = self.call(i, "onEvent", args) {
                    plugin_errors.push(PluginProblem {
                        plugin_id: self.plugins[i].manifest.id.clone(),
                        message: e.to_string(),
                    });
                }
            }
        }
        *self.shared.group.borrow_mut() = None;
        Outcome {
            result,
            changed: self.shared.writes.get() != self.writes_at_begin,
            dry_run: false,
            plugin_errors,
            logs: std::mem::take(&mut *self.shared.logs.borrow_mut()),
        }
    }

    fn find(&self, plugin_id: &str) -> Result<usize> {
        self.plugins
            .iter()
            .position(|m| m.manifest.id == plugin_id)
            .ok_or_else(|| match self.problems.iter().find(|p| p.plugin_id == plugin_id) {
                Some(p) => Error::Plugin(format!("plugin '{plugin_id}' failed to load: {}", p.message)),
                None if self.turned_off.iter().any(|m| m.id == plugin_id) => Error::Plugin(format!(
                    "plugin '{plugin_id}' is turned off; turn it on with `nestegg plugins on {plugin_id}`"
                )),
                None => Error::Plugin(format!("no plugin named '{plugin_id}'")),
            })
    }

    fn call(&self, i: usize, entry: &str, args: Value) -> Result<Value> {
        let m = &self.plugins[i];
        let id = &m.manifest.id;
        let Some(js) = &m.js else {
            return Err(Error::Plugin(format!("{id} has no main.js")));
        };
        run_js(js, id, entry, args)
    }
}

fn run_js(js: &Js, id: &str, entry: &str, args: Value) -> Result<Value> {
    js.deadline.set(Instant::now() + CALL_TIMEOUT);
    js.context.with(|ctx| {
        let f: Function = ctx.globals().get("__ne_call")?;
        match f.call::<_, String>((entry, args.to_string())) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(rquickjs::Error::Exception) => {
                Err(Error::Plugin(format!("{id}: {}", exception_message(&ctx))))
            }
            Err(e) => Err(Error::Plugin(format!("{id}: {e}"))),
        }
    })
}

/// Plugins write only their own collections; `_`-prefixed ones are the host's.
fn own_collection(collection: &str) -> nestegg_core::Result<()> {
    if collection.starts_with('_') {
        return Err(nestegg_core::Error::Invalid(format!(
            "collection '{collection}' starts with _, which is kept for Nestegg's notes about the plugin"
        )));
    }
    Ok(())
}

fn with_group(mut ctx: Ctx) -> Ctx {
    if ctx.group_id.is_none() {
        ctx.group_id = Some(new_group());
    }
    ctx
}

fn new_group() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("g{nanos:x}")
}

fn plugin_action(
    shared: &Shared,
    plugin_id: &str,
    allowed: &[String],
    name: &str,
    args: &str,
) -> nestegg_core::Result<Value> {
    if !allowed.iter().any(|a| a == name) {
        return Err(nestegg_core::Error::Invalid(format!(
            "plugin '{plugin_id}' has no permission for '{name}'; add it to permissions.actions in manifest.json"
        )));
    }
    let mut obj: Value = serde_json::from_str(args)?;
    let Some(map) = obj.as_object_mut() else {
        return Err(nestegg_core::Error::Invalid(
            "action arguments must be an object".into(),
        ));
    };
    map.insert("action".into(), json!(name));
    let action: Action = serde_json::from_value(obj)?;
    Ok(shared
        .apply(&shared.ctx_for(format!("plugin:{plugin_id}")), action)?
        .result)
}

/// Host functions answer `{"ok": ...}` or `{"error": "..."}`; the prelude
/// turns errors into JavaScript exceptions.
fn reply(r: nestegg_core::Result<Value>) -> String {
    match r {
        Ok(v) => json!({ "ok": v }).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

fn eval(ctx: &rquickjs::Ctx<'_>, source: &str, name: &str) -> Result<()> {
    match ctx.eval::<(), _>(source) {
        Ok(()) => Ok(()),
        Err(rquickjs::Error::Exception) => {
            Err(Error::Plugin(format!("{name}: {}", exception_message(ctx))))
        }
        Err(e) => Err(Error::Plugin(format!("{name}: {e}"))),
    }
}

/// Syntax-check the scripts of a plugin's page (every `.js` file in its folder
/// other than its `main.js`). Returns "file: error" for each that fails to
/// compile. Nothing is run.
pub fn check_page_scripts(m: &LoadedPlugin) -> Vec<String> {
    if m.manifest.ui.is_none() {
        return Vec::new();
    }
    let entry = m.dir.join(m.manifest.entry.as_deref().unwrap_or("main.js"));
    let mut files = Vec::new();
    collect_js(&m.dir, &mut files);
    files.retain(|f| *f != entry);
    files.sort();
    let (Ok(runtime), mut problems) = (Runtime::new(), Vec::new()) else {
        return Vec::new();
    };
    let Ok(context) = Context::full(&runtime) else {
        return Vec::new();
    };
    for file in files {
        let name = file
            .strip_prefix(&m.dir)
            .unwrap_or(&file)
            .display()
            .to_string();
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        context.with(|ctx| {
            // Compile as a classic script (wrapped in a function so nothing
            // runs), then as a module for files using import/export.
            let _ = ctx.globals().set("__src", source.as_str());
            let script = ctx.eval::<(), _>("new Function(__src)");
            if script.is_ok() {
                return;
            }
            let message = exception_message(&ctx);
            if rquickjs::Module::declare(ctx.clone(), name.as_str(), source.as_str()).is_ok() {
                return;
            }
            // Imports are loaded after the module parsed, and there is no
            // loader here, so failing to load one means the syntax is fine.
            if exception_message(&ctx).starts_with("could not load module") {
                return;
            }
            problems.push(format!(
                "{name}{}: {}",
                script_line(&message),
                message.lines().next().unwrap_or("syntax error")
            ));
        });
    }
    problems
}

/// ":<line>" from a QuickJS stack like "at <input>:110:2", corrected for the
/// two lines `new Function` adds before the body.
fn script_line(message: &str) -> String {
    message
        .split("<input>:")
        .nth(1)
        .and_then(|rest| rest.split(':').next())
        .and_then(|n| n.parse::<i64>().ok())
        .map(|n| format!(":{}", (n - 2).max(1)))
        .unwrap_or_default()
}

fn collect_js(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_js(&p, out);
        } else if p.extension().is_some_and(|x| x == "js") {
            out.push(p);
        }
    }
}

fn exception_message(ctx: &rquickjs::Ctx<'_>) -> String {
    let v = ctx.catch();
    if let Some(e) = v.as_exception() {
        let msg = e.message().unwrap_or_default();
        match e.stack() {
            Some(stack) if !stack.trim().is_empty() => format!("{msg}\n{}", stack.trim_end()),
            _ => msg,
        }
    } else if let Some(s) = v.as_string() {
        s.to_string().unwrap_or_default()
    } else {
        format!("{v:?}")
    }
}

/// A turned-off plugin's manifest, for listing it. Never fails: a manifest
/// that doesn't parse gives one with only the folder name.
fn read_manifest_loosely(dir: &Path, id: &str) -> Manifest {
    std::fs::read_to_string(dir.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Manifest>(&t).ok())
        .filter(|m| m.id == id)
        .unwrap_or_else(|| {
            serde_json::from_value(json!({ "id": id, "name": id })).expect("minimal manifest")
        })
}
