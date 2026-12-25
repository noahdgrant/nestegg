//! `nestegg screenshot`: render app pages in a headless browser the user
//! already has, so agents can see what they built.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::emulation::MediaFeature;
use chromiumoxide::handler::viewport::Viewport;
use chromiumoxide::page::ScreenshotParams;
use futures_util::StreamExt;
use serde::Serialize;

use crate::{Config, layout, page_errors};

pub struct Options {
    /// Layout page id; the first page when `None`.
    pub page: Option<String>,
    pub themes: Vec<Theme>,
    pub width: u32,
    pub height: u32,
    /// How long to let pages load and draw before capturing.
    pub wait: Duration,
    pub out_dir: PathBuf,
    /// Run before capturing; see [`parse_steps`]. Empty = one shot after load.
    pub steps: Vec<Step>,
}

/// One scripted step.
#[derive(Clone, Debug)]
pub enum Step {
    /// `{"click": ...}`, `{"fill": ...}` or `{"state": ...}`, run by the shell.
    Act(serde_json::Value),
    /// `{"wait": ms}`
    Wait(u64),
    /// `{"shot": "name"}`: capture now, as `<page>-<name>-<theme>.png`.
    Shot(String),
}

/// Parse a JSON array of steps:
/// - `{"click": "Rent"}` or `{"click": {"selector": "#legend .item"}}`: by
///   visible text (exact, innermost element) or CSS selector
/// - `{"fill": {"label": "Amount", "value": "12.50"}}` (or `text`/`selector`)
/// - `{"state": {"account_id": 2}}`: shared page state, as a sidebar sets it
/// - `{"wait": 500}`, `{"shot": "rent-hidden"}`
///
/// `click` and `fill` take `"plugin": "<id>"` to pick a region; otherwise the
/// first region with a match is used.
pub fn parse_steps(v: &serde_json::Value) -> Result<Vec<Step>> {
    let items = v
        .as_array()
        .ok_or_else(|| anyhow!("steps must be a JSON array"))?;
    items
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let obj = s
                .as_object()
                .ok_or_else(|| anyhow!("step {}: must be an object", i + 1))?;
            if let Some(ms) = obj.get("wait") {
                return ms
                    .as_u64()
                    .map(Step::Wait)
                    .ok_or_else(|| anyhow!("step {}: wait takes milliseconds", i + 1));
            }
            if let Some(name) = obj.get("shot") {
                let name = name.as_str().unwrap_or_default();
                if name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    bail!(
                        "step {}: shot takes a name of letters, digits, - and _",
                        i + 1
                    );
                }
                return Ok(Step::Shot(name.to_string()));
            }
            if ["click", "fill", "state"]
                .iter()
                .any(|k| obj.contains_key(*k))
            {
                return Ok(Step::Act(s.clone()));
            }
            bail!(
                "step {}: expected click, fill, state, wait or shot, got {s}",
                i + 1
            )
        })
        .collect()
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Serialize)]
pub struct Shot {
    pub page: String,
    pub screenshots: Vec<PathBuf>,
    /// Uncaught errors the page's scripts hit while loading.
    pub page_errors: Vec<String>,
    /// Regions whose content is taller than their frame: it scrolls, and
    /// the screenshot shows only the top.
    pub overflow: Vec<String>,
    /// What each scripted step did.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    pub browser: PathBuf,
}

pub async fn screenshot(cfg: Config, opts: Options) -> Result<Shot> {
    let pages = layout::LayoutState::load(&cfg.config_dir);
    if let Some(e) = &pages.error {
        bail!("the layout has an error, fix it first (`nestegg check`): {e}");
    }
    let ids: Vec<String> = pages.good["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["id"].as_str().map(String::from))
        .collect();
    let page = match opts.page.clone() {
        Some(p) if ids.contains(&p) => p,
        Some(p) => bail!("no page '{p}' in the layout; pages: {}", ids.join(", ")),
        None => ids
            .first()
            .cloned()
            .ok_or_else(|| anyhow!("the layout has no pages"))?,
    };
    let browser_path = find_browser()?;

    // Work on a copy of the book, so steps that click or fill things can't
    // change the user's data.
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let work = std::env::temp_dir().join(format!("nestegg-shot-{}-{run}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    let book = work.join("book.sqlite");
    if let Err(e) = nestegg_core::Book::open(&cfg.book).and_then(|b| b.copy_to(&book)) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(anyhow!(e).context(format!("copying {}", cfg.book.display())));
    }

    // A private server on a free port, for as long as this command runs.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let server = tokio::spawn(crate::serve_on(
        Config {
            book: book.clone(),
            // Never leave the copy for the person's own book, whatever
            // changes in the config folder during the shot.
            book_named: true,
            ..cfg
        },
        listener,
    ));

    let profile = work.join("browser");
    let result = capture(&browser_path, &profile, port, &page, &opts).await;
    server.abort();
    let page_errors: Vec<String> = page_errors::all(&book)
        .into_iter()
        .map(|e| format!("{}: {}", e.plugin_id, e.message))
        .collect();
    let _ = std::fs::remove_dir_all(&work);
    let captured = result?;
    let mut overflow = Vec::new();
    for (shot, sizes) in &captured.sizes {
        for (id, s) in sizes {
            if s.content > s.frame + 2 {
                let msg = format!(
                    "{id}{shot}: content is {}px tall but its frame shows {}px; it scrolls and the screenshot \
                     shows only the top. Fine for a long list; otherwise make it fit. To see more, use --height {}",
                    s.content,
                    s.frame,
                    opts.height + (s.content - s.frame)
                );
                if !overflow.contains(&msg) {
                    overflow.push(msg);
                }
            }
        }
    }
    let screenshots = captured.files;
    let steps = captured.steps;

    Ok(Shot {
        page,
        screenshots,
        page_errors,
        overflow,
        steps,
        browser: browser_path,
    })
}

#[derive(serde::Deserialize)]
struct Size {
    content: u32,
    frame: u32,
}

type Sizes = std::collections::BTreeMap<String, Size>;

struct Captured {
    files: Vec<PathBuf>,
    /// Per shot (" (shot <name>)" or ""): each region's content and frame height.
    sizes: Vec<(String, Sizes)>,
    steps: Vec<String>,
}

async fn capture(
    browser_path: &Path,
    profile: &Path,
    port: u16,
    page_id: &str,
    opts: &Options,
) -> Result<Captured> {
    let config = BrowserConfig::builder()
        .chrome_executable(browser_path)
        .user_data_dir(profile)
        // Only our own localhost pages are loaded, and some environments
        // (containers, WSL) can't start Chrome's sandbox.
        .no_sandbox()
        .viewport(Viewport {
            width: opts.width,
            height: opts.height,
            device_scale_factor: Some(1.0),
            emulating_mobile: false,
            is_landscape: opts.width > opts.height,
            has_touch: false,
        })
        .window_size(opts.width, opts.height)
        .launch_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| anyhow!("browser setup: {e}"))?;
    let (mut browser, mut handler) = Browser::launch(config)
        .await
        .with_context(|| format!("starting {}", browser_path.display()))?;
    let driver = tokio::spawn(async move { while handler.next().await.is_some() {} });

    let result = async {
        std::fs::create_dir_all(&opts.out_dir)
            .with_context(|| format!("creating {}", opts.out_dir.display()))?;
        let out_dir = opts.out_dir.canonicalize()?;
        let mut out = Captured { files: Vec::new(), sizes: Vec::new(), steps: Vec::new() };
        let mut default_steps = vec![Step::Shot(String::new())];
        let steps = if opts.steps.iter().any(|s| matches!(s, Step::Shot(_))) {
            &opts.steps
        } else {
            default_steps.splice(0..0, opts.steps.iter().cloned());
            &default_steps
        };
        for theme in &opts.themes {
            let page = browser.new_page("about:blank").await?;
            let scheme = match theme {
                Theme::Light => "light",
                Theme::Dark => "dark",
            };
            page.emulate_media_features(vec![MediaFeature {
                name: "prefers-color-scheme".into(),
                value: scheme.into(),
            }])
            .await?;
            // ?nosetup: the first-run currency question would cover new books.
            page.goto(format!("http://127.0.0.1:{port}/?nosetup#{page_id}")).await?;
            page.wait_for_navigation().await?;
            tokio::time::sleep(opts.wait).await;
            let first_theme = out.files.is_empty();
            for (i, step) in steps.iter().enumerate() {
                match step {
                    Step::Wait(ms) => tokio::time::sleep(Duration::from_millis(*ms)).await,
                    Step::Act(v) => {
                        let reply: serde_json::Value = page
                            .evaluate(format!(
                                "window.__nesteggAct({v}).then((ok) => ({{ ok }}), (e) => ({{ error: e.message }}))"
                            ))
                            .await?
                            .into_value()?;
                        let Some(done) = reply["ok"].as_str().map(String::from) else {
                            bail!("step {} {v} failed: {}", i + 1, reply["error"].as_str().unwrap_or("unknown error"));
                        };
                        if first_theme {
                            out.steps.push(format!("{}. {done}", i + 1));
                        }
                        // Let the page react and redraw.
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                    Step::Shot(name) => {
                        let stem = if name.is_empty() { page_id.to_string() } else { format!("{page_id}-{name}") };
                        let file = out_dir.join(format!("{stem}-{scheme}.png"));
                        page.save_screenshot(ScreenshotParams::builder().build(), &file).await?;
                        out.files.push(file);
                        if first_theme {
                            let raw: String = page
                                .evaluate("JSON.stringify(window.__nesteggSizes || {})")
                                .await?
                                .into_value()?;
                            let label = if name.is_empty() { String::new() } else { format!(" (shot {name})") };
                            out.sizes.push((label, serde_json::from_str(&raw).unwrap_or_default()));
                        }
                    }
                }
            }
            page.close().await?;
        }
        anyhow::Ok(out)
    }
    .await;
    let _ = browser.close().await;
    let _ = browser.wait().await;
    driver.abort();
    result
}

/// A Chrome, Chromium or Edge to drive: `NESTEGG_BROWSER`, then the usual
/// places (`CHROME`, PATH, install folders), then Playwright's downloads.
pub fn find_browser() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("NESTEGG_BROWSER") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Ok(p);
        }
        bail!(
            "NESTEGG_BROWSER is set to {}, which does not exist",
            p.display()
        );
    }
    if let Ok(p) = chromiumoxide::detection::default_executable(Default::default()) {
        return Ok(p);
    }
    if let Some(p) = playwright_browser() {
        return Ok(p);
    }
    bail!(
        "no Chrome, Chromium or Edge found. Install one, or set NESTEGG_BROWSER to its executable. \
         Under WSL the Windows browser can't be used; install Chromium inside WSL."
    )
}

fn playwright_browser() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?);
    let mut roots = vec![
        home.join(".cache/ms-playwright"),
        home.join("Library/Caches/ms-playwright"),
    ];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("ms-playwright"));
    }
    const CANDIDATES: &[&str] = &[
        "chrome-headless-shell-linux64/chrome-headless-shell",
        "chrome-linux/headless_shell",
        "chrome-linux/chrome",
        "chrome-linux64/chrome",
        "chrome-headless-shell-mac-arm64/chrome-headless-shell",
        "chrome-headless-shell-mac-x64/chrome-headless-shell",
        "chrome-headless-shell-win64/chrome-headless-shell.exe",
        "chrome-win/chrome.exe",
    ];
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("chromium"))
            })
            .collect();
        dirs.sort();
        // Newest download first.
        for dir in dirs.iter().rev() {
            for c in CANDIDATES {
                let p = dir.join(c);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}
