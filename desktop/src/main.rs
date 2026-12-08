//! Nestegg as a desktop app. It runs the same local server as `nestegg serve`
//! on a free port of 127.0.0.1, for the same book and config folder as the
//! command line (~/.config/nestegg, and the book its settings.json picks or
//! ~/.local/share/nestegg/book.sqlite),
//! and shows it in a window instead of a browser tab. Closing the window quits
//! the app and stops the server.

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Nestegg")
                    .inner_size(1280.0, 860.0)
                    .min_inner_size(720.0, 520.0)
                    .build()?;
            // The bundled page, which shows why Nestegg couldn't start.
            let start = window.url()?;
            tauri::async_runtime::spawn(async move {
                if let Err(e) = run_server(&window).await {
                    let mut url = start;
                    url.set_fragment(Some(&format!("{e:#}")));
                    let _ = window.navigate(url);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Nestegg");
}

/// Start the server, point the window at it, and keep serving until the app
/// quits.
async fn run_server(window: &tauri::WebviewWindow) -> Result<()> {
    let config_dir = nestegg_server::paths::default_config_dir()?;
    let cfg = nestegg_server::Config {
        book: nestegg_server::location::book_path(&config_dir)?,
        config_dir,
        port: 0,
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("finding a free port on 127.0.0.1")?;
    let port = listener.local_addr()?.port();
    // The listener is bound, so the page's first request waits for the server
    // instead of failing.
    window.navigate(format!("http://127.0.0.1:{port}/").parse()?)?;
    nestegg_server::serve_on(cfg, listener).await
}
