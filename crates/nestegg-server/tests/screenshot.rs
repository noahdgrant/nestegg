use std::time::Duration;

use nestegg_mods::install_defaults;
use nestegg_server::screenshot::{find_browser, screenshot, Options, Theme};
use nestegg_server::{install_default_layout, Config};

#[tokio::test]
async fn screenshots_a_layout_page_when_a_browser_is_available() {
    if find_browser().is_err() {
        eprintln!("skipped: no browser found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nestegg-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_defaults(&dir.join("config/mods")).unwrap();
    install_default_layout(&dir.join("config")).unwrap();
    let cfg = Config { book: dir.join("book.sqlite"), config_dir: dir.join("config"), port: 0 };
    let opts = Options {
        page: Some("accounts".into()),
        themes: vec![Theme::Light, Theme::Dark],
        width: 800,
        height: 600,
        wait: Duration::from_millis(800),
        out_dir: dir.join("shots"),
    };
    let shot = screenshot(cfg, opts).await.unwrap();
    assert_eq!(shot.screenshots.len(), 2);
    for f in &shot.screenshots {
        let bytes = std::fs::read(f).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"), "{} is not a PNG", f.display());
    }
    assert!(shot.page_errors.is_empty(), "{:?}", shot.page_errors);
    let missing = screenshot(
        Config { book: dir.join("book.sqlite"), config_dir: dir.join("config"), port: 0 },
        Options {
            page: Some("nope".into()),
            themes: vec![Theme::Light],
            width: 800,
            height: 600,
            wait: Duration::ZERO,
            out_dir: dir.join("shots"),
        },
    )
    .await;
    assert!(missing.err().unwrap().to_string().contains("pages: accounts, review"));
    std::fs::remove_dir_all(&dir).unwrap();
}
