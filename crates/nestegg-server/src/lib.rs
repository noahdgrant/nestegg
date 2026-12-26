//! Local web server for Nestegg: serves the shell, the UI kit and each
//! plugin's UI, and answers the shell's API calls.
//!
//! Security model:
//! - Binds to 127.0.0.1 only, and rejects requests whose Host header is not
//!   localhost (blocks DNS-rebinding attacks from web pages).
//! - Every API call needs a random token that only the shell page has.
//! - Plugin UIs run in sandboxed iframes with an opaque origin and a strict
//!   Content-Security-Policy: no network access and no token. They reach the
//!   book only by messaging the shell, which calls the API on their behalf
//!   with their plugin id, and the host checks that plugin's permissions.

mod assets;
pub mod backups;
mod layout;
pub mod location;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result};
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use nestegg_core::{Action, Ctx, UndoTarget};
use nestegg_plugins::Host;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot};
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::BroadcastStream;

pub mod defaults;
/// Check `layouts/main.json` in a config folder: Ok, or what is wrong.
/// A missing layout is fine; the default is used.
mod guide;
pub mod page_errors;
pub mod paths;
pub mod plugins;
pub mod screenshot;
pub mod settings;
pub mod setup;
pub use guide::{GuidePaths, chat_guide, guide, write_agent_files};
pub use layout::install_default as install_default_layout;

pub fn check_layout(config_dir: &Path) -> Result<(), String> {
    if !config_dir.join("layouts/main.json").exists() {
        return Ok(());
    }
    let mut s = layout::LayoutState::load(config_dir);
    s.reload(config_dir);
    match s.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

pub struct Config {
    pub book: PathBuf,
    /// Holds `plugins/` and `layouts/`.
    pub config_dir: PathBuf,
    pub port: u16,
    /// The book was named (`--book`, `NESTEGG_BOOK`), not taken from
    /// settings.json: the server stays on it and refuses to move it.
    pub book_named: bool,
}

type Job = Box<dyn FnOnce(&mut Host) + Send>;

/// The host is single-threaded (it owns JavaScript runtimes), so it lives
/// on its own thread and requests are sent to it as jobs.
#[derive(Clone)]
struct HostHandle(std::sync::mpsc::Sender<Job>);

impl HostHandle {
    async fn run<R, F>(&self, f: F) -> R
    where
        R: Send + 'static,
        F: FnOnce(&mut Host) -> R + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.0
            .send(Box::new(move |h| {
                let _ = tx.send(f(h));
            }))
            .expect("host thread stopped");
        rx.await.expect("host thread stopped")
    }
}

#[derive(Clone)]
struct AppState {
    host: HostHandle,
    token: Arc<str>,
    port: u16,
    events: broadcast::Sender<String>,
    /// The book in use; it changes when the book is moved (see location.rs).
    book: Arc<Mutex<PathBuf>>,
    config_dir: Arc<Path>,
    book_named: bool,
    layout: Arc<Mutex<layout::LayoutState>>,
}

impl AppState {
    fn plugins_dir(&self) -> PathBuf {
        self.config_dir.join("plugins")
    }

    /// Load the plugins again, honouring which are turned off.
    async fn reload_plugins(&self) -> Result<(), String> {
        let dir = self.plugins_dir();
        let off = settings::disabled_plugins(&self.config_dir).map_err(|e| e.to_string())?;
        self.host
            .run(move |h| h.reload(&dir, &off).map_err(|e| e.to_string()))
            .await
    }

    fn book_path(&self) -> PathBuf {
        self.book.lock().unwrap().clone()
    }

    /// Carry out a book location plan on the host thread: copy or open the
    /// book there and load the plugins against it.
    async fn relocate(&self, plan: location::Plan) -> Result<location::Outcome, String> {
        let dir = self.plugins_dir();
        let config_dir = self.config_dir.to_path_buf();
        let off = settings::disabled_plugins(&self.config_dir).map_err(|e| e.to_string())?;
        let out = self
            .host
            .run(move |h| {
                let mut holder = HostHolder {
                    host: h,
                    plugins_dir: dir,
                    off,
                };
                location::carry_out(&plan, &mut holder, &config_dir).map_err(|e| format!("{e:#}"))
            })
            .await?;
        *self.book.lock().unwrap() = out.book.clone();
        self.write_guide().await;
        self.notify("reload");
        Ok(out)
    }

    /// Follow settings.json when its book changed elsewhere: by hand, or by
    /// another Nestegg moving the book.
    async fn follow_book_setting(&self) {
        if self.book_named {
            return;
        }
        let Ok(wanted) = location::book_path(&self.config_dir) else {
            return;
        };
        if wanted == self.book_path() {
            return;
        }
        if !wanted.exists() {
            eprintln!(
                "settings.json picks the book {}, which doesn't exist; still using {}",
                wanted.display(),
                self.book_path().display()
            );
            return;
        }
        match self
            .relocate(location::Plan::Open {
                book: wanted.clone(),
            })
            .await
        {
            Ok(_) => eprintln!("Now using the book {}", wanted.display()),
            Err(e) => eprintln!("switching to the book {} failed: {e}", wanted.display()),
        }
    }

    fn notify(&self, kind: &str) {
        let _ = self.events.send(json!({ "type": kind }).to_string());
    }

    /// Regenerate AGENTS.md in the config folder from the loaded plugins, if
    /// this run keeps the guide there (see paths.rs).
    async fn write_guide(&self) {
        if !paths::keeps_guide(&self.config_dir, self.book_named) {
            return;
        }
        let (book, config_dir, port) = (self.book_path(), self.config_dir.clone(), self.port);
        let text = self
            .host
            .run(move |h| {
                guide(
                    h,
                    &GuidePaths {
                        book: &book,
                        config_dir: &config_dir,
                        port,
                    },
                )
            })
            .await;
        if let Err(e) = write_agent_files(&self.config_dir, &text) {
            eprintln!("writing AGENTS.md failed: {e}");
        }
    }
}

pub async fn serve(cfg: Config) -> Result<()> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    println!("Nestegg is running at http://127.0.0.1:{}/", cfg.port);
    serve_on(cfg, listener).await
}

/// Serve on an already bound listener; its port wins over `cfg.port`.
pub async fn serve_on(mut cfg: Config, listener: tokio::net::TcpListener) -> Result<()> {
    cfg.port = listener.local_addr()?.port();
    for line in defaults::on_start(&cfg.config_dir)?.changes() {
        eprintln!("{line}");
    }
    let plugins_dir = cfg.config_dir.join("plugins");
    let off = settings::disabled_plugins(&cfg.config_dir)?;
    if let Some(dir) = cfg.book.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }

    let (events, _) = broadcast::channel(64);
    let host = {
        // The CLI or an agent changed the book: tell open pages to refresh.
        let events = events.clone();
        let config_dir = cfg.config_dir.clone();
        start_host(
            cfg.book.clone(),
            config_dir,
            plugins_dir.clone(),
            off,
            move || {
                let _ = events.send(json!({ "type": "data" }).to_string());
            },
        )?
    };
    let mut token_bytes = [0u8; 24];
    getrandom::fill(&mut token_bytes).map_err(|e| anyhow::anyhow!("random token: {e}"))?;
    let token: String = token_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let state = AppState {
        host,
        token: token.into(),
        port: cfg.port,
        events,
        book: Arc::new(Mutex::new(cfg.book.clone())),
        config_dir: cfg.config_dir.clone().into(),
        book_named: cfg.book_named,
        layout: Arc::new(Mutex::new(layout::LayoutState::load(&cfg.config_dir))),
    };
    state.write_guide().await;
    let _watcher = watch_config(state.clone())?;

    let api = Router::new()
        .route("/state", get(api_state))
        .route("/events", get(api_events))
        .route("/undo", post(api_undo))
        .route("/book/currency", post(api_book_currency))
        .route("/book/location", get(api_book_location).post(api_book_move))
        .route("/setup/accounts", post(api_setup_accounts))
        .route(
            "/setup/gnucash",
            // GnuCash books can be large; the default limit is 2 MB.
            post(api_setup_gnucash).layer(axum::extract::DefaultBodyLimit::max(200 * 1024 * 1024)),
        )
        .route("/plugins", get(api_plugins))
        .route("/plugins/{id}", post(api_plugin_set))
        .route("/plugin/{id}/query", post(api_query))
        .route("/plugin/{id}/action", post(api_action))
        .route("/plugin/{id}/command", post(api_command))
        .route("/plugin/{id}/import", post(api_import))
        .route("/plugin/{id}/error", post(api_page_error))
        .layer(middleware::from_fn_with_state(state.clone(), require_token));

    let app = Router::new()
        .route("/", get(shell))
        .route("/shell.js", get(|| async { js(assets::SHELL_JS) }))
        .route("/setup.js", get(|| async { js(assets::SETUP_JS) }))
        .route("/kit/kit.js", get(|| async { js(assets::KIT_JS) }))
        .route("/kit/kit.css", get(|| async { css(assets::KIT_CSS) }))
        .route("/plugins/{id}/{*file}", get(plugin_file))
        .nest("/api", api)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_local_host,
        ))
        .with_state(state);

    axum::serve(listener, app).await?;
    Ok(())
}

/// The plugin host as a book holder: a new book gets the plugins loaded again.
struct HostHolder<'a> {
    host: &'a mut Host,
    plugins_dir: PathBuf,
    off: std::collections::BTreeSet<String>,
}

impl location::Holder for HostHolder<'_> {
    fn copy_to(&self, dest: &Path) -> Result<()> {
        Ok(nestegg_core::backup::write_to(&self.host.book(), dest)?)
    }
    fn replace(&mut self, new: nestegg_core::Book) -> Result<()> {
        *self.host = Host::load(new, &self.plugins_dir, &self.off)?;
        Ok(())
    }
}

/// How often the host checks whether another process changed the book.
const EXTERNAL_POLL: Duration = Duration::from_secs(1);

fn start_host(
    book_path: PathBuf,
    config_dir: PathBuf,
    plugins_dir: PathBuf,
    off: std::collections::BTreeSet<String>,
    on_external_change: impl Fn() + Send + 'static,
) -> Result<HostHandle> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("nestegg-host".into())
        .spawn(move || {
            let host = backups::open_book(&book_path, &config_dir, backups::When::Starting)
                .map_err(|e| format!("{e:#}"))
                .and_then(|book| Host::load(book, &plugins_dir, &off).map_err(|e| e.to_string()));
            let mut host = match host {
                Ok(h) => {
                    for p in &h.problems {
                        eprintln!(
                            "warning: plugin '{}' did not load: {}",
                            p.plugin_id, p.message
                        );
                    }
                    let _ = ready_tx.send(Ok(()));
                    h
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let version = |h: &Host| h.book().data_version().ok();
            let mut seen = version(&host);
            loop {
                match rx.recv_timeout(EXTERNAL_POLL) {
                    Ok(job) => job(&mut host),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                // data_version only moves for commits by other connections.
                let now = version(&host);
                if now != seen {
                    seen = now;
                    on_external_change();
                }
            }
        })?;
    ready_rx
        .recv()
        .context("host thread exited")?
        .map_err(anyhow::Error::msg)?;
    Ok(HostHandle(tx))
}

/// Reload plugins and layouts when files in the config folder change, then
/// tell the shell to refresh.
fn watch_config(state: AppState) -> Result<notify::RecommendedWatcher> {
    use notify::Watcher;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && !matches!(ev.kind, notify::EventKind::Access(_))
            && !ev.paths.iter().all(|p| {
                p.file_name().is_some_and(|n| {
                    n == defaults::RECORD || guide::GENERATED.iter().any(|g| n == *g)
                })
            })
        {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(&state.config_dir, notify::RecursiveMode::Recursive)?;
    tokio::spawn(async move {
        while rx.recv().await.is_some() {
            // Editors write files in several steps; wait for them to settle.
            tokio::time::sleep(Duration::from_millis(250)).await;
            while rx.try_recv().is_ok() {}
            state.follow_book_setting().await;
            if let Err(e) = state.reload_plugins().await {
                eprintln!("reloading plugins failed: {e}");
            }
            state.layout.lock().unwrap().reload(&state.config_dir);
            state.write_guide().await;
            state.notify("reload");
        }
    });
    Ok(watcher)
}

// ---- guards ----------------------------------------------------------------

async fn require_local_host(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let ok = host == format!("127.0.0.1:{}", s.port) || host == format!("localhost:{}", s.port);
    if !ok {
        return (StatusCode::FORBIDDEN, "Nestegg only answers on localhost").into_response();
    }
    next.run(req).await
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

async fn require_token(
    State(s): State<AppState>,
    Query(q): Query<TokenQuery>,
    req: Request,
    next: Next,
) -> Response {
    let given = req
        .headers()
        .get("x-nestegg-token")
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned)
        // EventSource cannot set headers, so /events takes it in the query.
        .or(q.token);
    if given.as_deref() != Some(&*s.token) {
        return (StatusCode::UNAUTHORIZED, "missing or wrong token").into_response();
    }
    next.run(req).await
}

// ---- pages and files -------------------------------------------------------

fn js(body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "null"),
        ],
        body,
    )
        .into_response()
}

/// Load a page's scripts in CORS mode (see `plugin_file`) unless it says
/// otherwise.
fn cors_scripts(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        let (before, tag) = rest.split_at(i);
        out.push_str(before);
        let end = tag.find('>').map_or(tag.len(), |e| e + 1);
        let open = &tag[..end];
        if open.contains(" src=") && !open.contains("crossorigin") {
            out.push_str("<script crossorigin=\"anonymous\"");
            out.push_str(&open["<script".len()..]);
        } else {
            out.push_str(open);
        }
        rest = &tag[end..];
    }
    out.push_str(rest);
    out
}

fn css(body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], body).into_response()
}

async fn shell(State(s): State<AppState>) -> Response {
    let html = assets::SHELL_HTML.replace("__NESTEGG_TOKEN__", &s.token);
    let mut res = Html(html).into_response();
    res.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; frame-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'",
        ),
    );
    res
}

/// Serve a file from a plugin's folder, sandboxed: an opaque origin (so no
/// cookies, storage or token), scripts and styles only from this server, and
/// no network connections at all.
async fn plugin_file(
    State(s): State<AppState>,
    UrlPath((id, file)): UrlPath<(String, String)>,
) -> Response {
    let dir = s.plugins_dir().join(&id);
    let path = dir.join(&file);
    let (Ok(dir), Ok(path)) = (dir.canonicalize(), path.canonicalize()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !path.starts_with(&dir) || !path.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(mut bytes) = tokio::fs::read(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "html" {
        bytes = cors_scripts(&String::from_utf8_lossy(&bytes)).into_bytes();
    }
    let mime = match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    let origin = format!("http://127.0.0.1:{0} http://localhost:{0}", s.port);
    let csp = format!(
        "sandbox allow-scripts allow-forms allow-modals; default-src 'none'; \
         script-src {origin}; style-src {origin} 'unsafe-inline'; img-src {origin} data:; \
         font-src {origin}; connect-src 'none'; form-action 'none'; frame-ancestors {origin}"
    );
    let mut res = (StatusCode::OK, bytes).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Plugin pages have an opaque ("null") origin. Allowing it lets their
    // scripts load in CORS mode, so error reports carry real messages
    // instead of "Script error.".
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("null"),
    );
    if let Ok(v) = HeaderValue::from_str(&csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    res
}

// ---- API -------------------------------------------------------------------

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn bad(e: impl ToString) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, e.to_string())
}

type ApiResult = Result<Json<Value>, ApiError>;

async fn api_state(State(s): State<AppState>) -> ApiResult {
    let (views, problems, book, off) = s
        .host
        .run(|h| {
            let views: Vec<Value> =
                h.plugins()
                    .filter_map(|m| {
                        m.manifest.ui.as_ref().map(
                            |ui| json!({ "id": m.manifest.id, "name": m.manifest.name, "ui": ui }),
                        )
                    })
                    .collect();
            let book = h.book();
            let book = json!({
                "currency": book.currency().ok(),
                "needs_currency": book.needs_currency().unwrap_or(false),
                "needs_setup": setup::needs_setup(&book),
            });
            let off: Vec<Value> = h
                .turned_off
                .iter()
                .map(|m| json!({ "id": m.id, "name": m.name }))
                .collect();
            (views, json!(h.problems), book, off)
        })
        .await;
    let layout = s.layout.lock().unwrap();
    Ok(Json(json!({
        "layout": layout.good,
        "layout_error": layout.error,
        "views": views,
        "problems": problems,
        "book": book,
        "turned_off": off,
    })))
}

async fn api_plugins(State(s): State<AppState>) -> ApiResult {
    let dir = s.plugins_dir();
    let list = s.host.run(move |h| plugins::list(h, &dir)).await;
    Ok(Json(json!({ "plugins": list })))
}

#[derive(Deserialize)]
struct PluginSetBody {
    on: bool,
}

/// Turn a plugin on or off from the Plugins pane. The setting lives in
/// settings.json; plugins reload right away so the pane shows the result.
async fn api_plugin_set(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<PluginSetBody>,
) -> ApiResult {
    if !s.plugins_dir().join(&id).join("manifest.json").is_file() {
        return Err(bad(format!("no plugin '{id}'")));
    }
    let changed = settings::set_plugin_enabled(&s.config_dir, &id, b.on).map_err(bad)?;
    if changed {
        s.reload_plugins().await.map_err(bad)?;
        s.write_guide().await;
        s.notify("reload");
    }
    api_plugins(State(s)).await
}

#[derive(Deserialize)]
struct CurrencyBody {
    currency: String,
}

/// The first-run prompt: the person sets the book's currency themselves, so
/// it goes through as the user rather than a plugin.
async fn api_book_currency(State(s): State<AppState>, Json(b): Json<CurrencyBody>) -> ApiResult {
    let out = s
        .host
        .run(move |h| {
            h.book()
                .apply(
                    &Ctx::user(),
                    Action::BookSetCurrency {
                        currency: b.currency,
                    },
                )
                .map(|a| a.result)
        })
        .await
        .map_err(bad)?;
    s.notify("data");
    Ok(Json(out))
}

/// Why a server on a named book won't move it; the command line says the same.
pub const BOOK_NAMED: &str =
    "--book or NESTEGG_BOOK picks the book for this run only; leave it out to move the book";

async fn api_book_location(State(s): State<AppState>) -> ApiResult {
    Ok(Json(json!(
        location::describe(&s.book_path()).map_err(bad)?
    )))
}

#[derive(Deserialize)]
struct BookMoveBody {
    folder: String,
    /// Only say what choosing the folder would do.
    #[serde(default)]
    dry_run: bool,
}

async fn api_book_move(State(s): State<AppState>, Json(b): Json<BookMoveBody>) -> ApiResult {
    if s.book_named {
        return Err(bad(BOOK_NAMED.to_string()));
    }
    let plan = location::plan(&s.book_path(), &b.folder).map_err(|e| bad(format!("{e:#}")))?;
    if b.dry_run {
        return Ok(Json(json!({ "plan": plan })));
    }
    let out = s.relocate(plan.clone()).await.map_err(bad)?;
    let here = location::describe(&out.book).map_err(bad)?;
    Ok(Json(
        json!({ "plan": plan, "outcome": out, "location": here }),
    ))
}

#[derive(Deserialize)]
struct SetupAccountsBody {
    accounts: Vec<setup::NewAccount>,
}

async fn api_setup_accounts(
    State(s): State<AppState>,
    Json(b): Json<SetupAccountsBody>,
) -> ApiResult {
    let out = s
        .host
        .run(move |h| setup::create_accounts(h, b.accounts))
        .await
        .map_err(bad)?;
    s.notify("data");
    Ok(Json(out))
}

#[derive(Deserialize)]
struct GnucashQuery {
    #[serde(default)]
    dry_run: bool,
}

async fn api_setup_gnucash(
    State(s): State<AppState>,
    Query(q): Query<GnucashQuery>,
    body: axum::body::Bytes,
) -> ApiResult {
    let out = s
        .host
        .run(move |h| setup::import_gnucash(h, &body, q.dry_run))
        .await
        .map_err(bad)?;
    if !q.dry_run {
        s.notify("data");
    }
    Ok(Json(out))
}

async fn api_events(State(s): State<AppState>) -> impl IntoResponse {
    let stream = BroadcastStream::new(s.events.subscribe()).filter_map(|m| {
        m.ok()
            .map(|data| Ok::<_, std::convert::Infallible>(SseEvent::default().data(data)))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn api_undo(State(s): State<AppState>) -> ApiResult {
    let undone = s
        .host
        .run(|h| h.book().undo(&Ctx::user(), UndoTarget::Last))
        .await
        .map_err(bad)?;
    s.notify("data");
    Ok(Json(json!({ "undone": undone })))
}

#[derive(Deserialize)]
struct QueryBody {
    sql: String,
}

async fn api_query(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<QueryBody>,
) -> ApiResult {
    let rows = s
        .host
        .run(move |h| h.plugin_query(&id, &b.sql))
        .await
        .map_err(bad)?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct ActionBody {
    name: String,
    #[serde(default)]
    args: Value,
}

async fn api_action(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<ActionBody>,
) -> ApiResult {
    let mut obj = if b.args.is_null() { json!({}) } else { b.args };
    let Some(map) = obj.as_object_mut() else {
        return Err(bad("args must be an object"));
    };
    map.insert("action".into(), json!(b.name));
    let action: Action = serde_json::from_value(obj).map_err(bad)?;
    let out = s
        .host
        .run(move |h| h.plugin_action(&id, action).map(|o| json!(o)))
        .await
        .map_err(bad)?;
    s.notify("data");
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CommandBody {
    command: String,
    #[serde(default)]
    args: Value,
}

async fn api_command(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<CommandBody>,
) -> ApiResult {
    let args = if b.args.is_null() { json!({}) } else { b.args };
    let out = s
        .host
        .run(move |h| {
            h.command(Ctx::new(format!("plugin:{id}")), &id, &b.command, args)
                .map(|o| json!(o))
        })
        .await
        .map_err(bad)?;
    // Only announce real changes: views refresh on "data", and a read-only
    // command like "list" announcing would make them refresh forever.
    if out["changed"] == json!(true) {
        s.notify("data");
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct PageErrorBody {
    message: String,
}

async fn api_page_error(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<PageErrorBody>,
) -> ApiResult {
    let known = s.host.run({
        let id = id.clone();
        move |h| h.get(&id).is_some()
    });
    if !known.await {
        return Err(bad(format!("no plugin '{id}'")));
    }
    eprintln!("page error in {id}: {}", b.message);
    page_errors::record(&s.book_path(), &id, &b.message).map_err(bad)?;
    Ok(Json(json!(null)))
}

#[derive(Deserialize)]
struct ImportBody {
    account_id: i64,
    #[serde(default = "default_parser")]
    parser: String,
    file_name: String,
    text: String,
    #[serde(default)]
    mapping: Option<Value>,
}

fn default_parser() -> String {
    "generic-csv".into()
}

async fn api_import(
    State(s): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult {
    let out = s
        .host
        .run(move |h| {
            h.require(&id, "import.rows")?;
            let mut options = json!({});
            if let Some(m) = b.mapping {
                options["mapping"] = m;
            }
            h.import_file(
                Ctx::new(format!("plugin:{id}")),
                b.account_id,
                &b.parser,
                &b.file_name,
                &b.text,
                options,
            )
            .map(|o| json!(o))
        })
        .await
        .map_err(bad)?;
    s.notify("data");
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    #[test]
    fn page_scripts_load_in_cors_mode() {
        let html = r#"<script src="/kit/kit.js"></script><script>inline()</script><script crossorigin="use-credentials" src="a.js"></script>"#;
        assert_eq!(
            super::cors_scripts(html),
            r#"<script crossorigin="anonymous" src="/kit/kit.js"></script><script>inline()</script><script crossorigin="use-credentials" src="a.js"></script>"#
        );
    }
}
