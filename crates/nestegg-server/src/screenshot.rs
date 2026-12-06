//! `nestegg screenshot`: render app pages in a headless browser the user
//! already has, so agents can see what they built.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::emulation::MediaFeature;
use chromiumoxide::handler::viewport::Viewport;
use chromiumoxide::page::ScreenshotParams;
use futures_util::StreamExt;
use serde::Serialize;

use crate::{layout, page_errors, Config};

pub struct Options {
    /// Layout page id; the first page when `None`.
    pub page: Option<String>,
    pub themes: Vec<Theme>,
    pub width: u32,
    pub height: u32,
    /// How long to let pages load and draw before capturing.
    pub wait: Duration,
    pub out_dir: PathBuf,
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
        None => ids.first().cloned().ok_or_else(|| anyhow!("the layout has no pages"))?,
    };
    let browser_path = find_browser()?;

    // A private server on a free port, for as long as this command runs.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let book = cfg.book.clone();
    let server = tokio::spawn(crate::serve_on(cfg, listener));

    let errors_before = page_errors::all(&book).len();
    let profile = std::env::temp_dir().join(format!("nestegg-browser-{}", std::process::id()));
    let result = capture(&browser_path, &profile, port, &page, &opts).await;
    server.abort();
    let _ = std::fs::remove_dir_all(&profile);
    let (screenshots, sizes) = result?;
    let overflow = sizes
        .into_iter()
        .filter(|(_, s)| s.content > s.frame + 2)
        .map(|(id, s)| {
            format!(
                "{id}: content is {}px tall but its frame shows {}px; it scrolls and the screenshot shows only the top. \
                 Make it fit, or see the rest with --height {}",
                s.content,
                s.frame,
                opts.height + (s.content - s.frame)
            )
        })
        .collect();

    let page_errors = page_errors::all(&book)
        .into_iter()
        .skip(errors_before)
        .map(|e| format!("{}: {}", e.mod_id, e.message))
        .collect();
    Ok(Shot { page, screenshots, page_errors, overflow, browser: browser_path })
}

#[derive(serde::Deserialize)]
struct Size {
    content: u32,
    frame: u32,
}

async fn capture(
    browser_path: &Path,
    profile: &Path,
    port: u16,
    page_id: &str,
    opts: &Options,
) -> Result<(Vec<PathBuf>, std::collections::BTreeMap<String, Size>)> {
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
        let mut files = Vec::new();
        let mut sizes = std::collections::BTreeMap::new();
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
            page.goto(format!("http://127.0.0.1:{port}/#{page_id}")).await?;
            page.wait_for_navigation().await?;
            tokio::time::sleep(opts.wait).await;
            let file = out_dir.join(format!("{page_id}-{scheme}.png"));
            page.save_screenshot(ScreenshotParams::builder().build(), &file).await?;
            files.push(file);
            if sizes.is_empty() {
                let raw: String = page
                    .evaluate("JSON.stringify(window.__nesteggSizes || {})")
                    .await?
                    .into_value()?;
                sizes = serde_json::from_str(&raw).unwrap_or_default();
            }
            page.close().await?;
        }
        anyhow::Ok((files, sizes))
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
        bail!("NESTEGG_BROWSER is set to {}, which does not exist", p.display());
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
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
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
