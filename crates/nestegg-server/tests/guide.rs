use std::path::PathBuf;

use nestegg_core::{Action, Book};
use nestegg_plugins::{Host, install_defaults};
use nestegg_server::{GuidePaths, guide, write_agent_files};

#[test]
fn guide_covers_this_install_and_agent_files_are_written_once() {
    let dir = std::env::temp_dir().join(format!("nestegg-guide-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let plugins = dir.join("plugins");
    install_defaults(&plugins).unwrap();
    let host = Host::load(
        Book::open_in_memory().unwrap(),
        &plugins,
        &Default::default(),
    )
    .unwrap();
    let book = PathBuf::from("/books/home.sqlite");
    let text = guide(
        &host,
        &GuidePaths {
            book: &book,
            config_dir: &dir,
            port: 7420,
        },
    );

    assert!(!text.contains("{{"), "unfilled placeholder");
    assert!(text.contains("/books/home.sqlite"));
    for name in Action::NAMES {
        assert!(text.contains(&format!("nestegg action {name} '")), "{name}");
    }
    for m in host.plugins() {
        assert!(
            text.contains(&format!("(`{}`)", m.manifest.id)),
            "{}",
            m.manifest.id
        );
    }
    assert!(text.contains("| `v_transactions` | transaction_id, date,"));
    assert!(text.contains("| `i_suggestions` | source,"));
    assert!(text.contains("  - `approve_all`: {min_confidence?"));
    assert!(text.contains("- Folder: `plugins/register/`"));

    write_agent_files(&dir, &text).unwrap();
    let agents = dir.join("AGENTS.md");
    let first = std::fs::metadata(&agents).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_agent_files(&dir, &text).unwrap();
    assert_eq!(
        std::fs::metadata(&agents).unwrap().modified().unwrap(),
        first,
        "rewrote unchanged AGENTS.md"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
