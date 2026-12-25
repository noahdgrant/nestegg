use std::time::Duration;

use nestegg_core::Book;
use nestegg_plugins::install_defaults;
use nestegg_server::screenshot::{Options, Theme, find_browser, parse_steps, screenshot};
use serde_json::json;

#[test]
fn steps_parse_and_bad_ones_are_explained() {
    let steps = parse_steps(&json!([
        {"state": {"account_id": 2}}, {"click": "Rent"}, {"wait": 100}, {"shot": "after"}
    ]))
    .unwrap();
    assert_eq!(steps.len(), 4);
    let err = parse_steps(&json!([{"shot": "../x"}]))
        .unwrap_err()
        .to_string();
    assert!(err.contains("step 1: shot takes a name"), "{err}");
    let err = parse_steps(&json!([{"tap": "Rent"}]))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("expected click, fill, state, wait or shot"),
        "{err}"
    );
}

#[tokio::test]
async fn steps_drive_the_page_without_touching_the_real_book() {
    if find_browser().is_err() {
        eprintln!("skipped: no browser found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nestegg-steps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_defaults(&dir.join("config/plugins")).unwrap();
    install_default_layout(&dir.join("config")).unwrap();
    drop(Book::open(dir.join("book.sqlite")).unwrap());
    let cfg = || Config {
        book: dir.join("book.sqlite"),
        config_dir: dir.join("config"),
        port: 0,
        book_named: false,
    };
    let opts = |steps| Options {
        page: Some("accounts".into()),
        themes: vec![Theme::Light],
        width: 800,
        height: 600,
        wait: Duration::from_millis(800),
        out_dir: dir.join("shots"),
        steps,
    };

    // Create an account through the sidebar's form, opened from the empty Accounts section.
    let steps = parse_steps(&json!([
        {"click": "Add a bank account"},
        {"fill": {"text": "Account name", "value": "Savings"}},
        {"click": "Add", "plugin": "accounts-sidebar"},
        {"shot": "added"}
    ]))
    .unwrap();
    let shot = screenshot(cfg(), opts(steps)).await.unwrap();
    assert_eq!(shot.steps.len(), 3, "{:?}", shot.steps);
    assert!(shot.screenshots[0].ends_with("accounts-added-light.png"));
    assert!(shot.page_errors.is_empty(), "{:?}", shot.page_errors);
    let n = Book::open(dir.join("book.sqlite"))
        .unwrap()
        .query("SELECT COUNT(*) AS n FROM v_accounts WHERE name = 'Savings'")
        .unwrap()
        .rows[0]["n"]
        .clone();
    assert_eq!(n, 0, "a screenshot step changed the real book");

    let err = screenshot(
        cfg(),
        opts(parse_steps(&json!([{"click": "Nope"}])).unwrap()),
    )
    .await
    .err()
    .unwrap()
    .to_string();
    assert!(
        err.contains(r#"nothing to click matching \"Nope\""#) || err.contains("nothing to click"),
        "{err}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
use nestegg_server::{Config, install_default_layout};

#[tokio::test]
async fn screenshots_a_layout_page_when_a_browser_is_available() {
    if find_browser().is_err() {
        eprintln!("skipped: no browser found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nestegg-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_defaults(&dir.join("config/plugins")).unwrap();
    install_default_layout(&dir.join("config")).unwrap();
    let cfg = Config {
        book: dir.join("book.sqlite"),
        config_dir: dir.join("config"),
        port: 0,
        book_named: false,
    };
    let opts = Options {
        page: Some("accounts".into()),
        themes: vec![Theme::Light, Theme::Dark],
        width: 800,
        height: 600,
        wait: Duration::from_millis(800),
        out_dir: dir.join("shots"),
        steps: Vec::new(),
    };
    let shot = screenshot(cfg, opts).await.unwrap();
    assert_eq!(shot.screenshots.len(), 2);
    for f in &shot.screenshots {
        let bytes = std::fs::read(f).unwrap();
        assert!(
            bytes.starts_with(b"\x89PNG"),
            "{} is not a PNG",
            f.display()
        );
    }
    assert!(shot.page_errors.is_empty(), "{:?}", shot.page_errors);
    let missing = screenshot(
        Config {
            book: dir.join("book.sqlite"),
            config_dir: dir.join("config"),
            port: 0,
            book_named: false,
        },
        Options {
            page: Some("nope".into()),
            themes: vec![Theme::Light],
            width: 800,
            height: 600,
            wait: Duration::ZERO,
            out_dir: dir.join("shots"),
            steps: Vec::new(),
        },
    )
    .await;
    assert!(
        missing
            .err()
            .unwrap()
            .to_string()
            .contains("pages: accounts, review, journal, budget, spending")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn budget_and_spending_pages_render_with_data_and_after_a_change() {
    use nestegg_core::{Action, Ctx};
    use nestegg_plugins::Host;
    if find_browser().is_err() {
        eprintln!("skipped: no browser found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nestegg-budget-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_defaults(&dir.join("config/plugins")).unwrap();
    install_default_layout(&dir.join("config")).unwrap();
    {
        let mut host = Host::load(
            Book::open(dir.join("book.sqlite")).unwrap(),
            &dir.join("config/plugins"),
            &Default::default(),
        )
        .unwrap();
        let mut act = |v: serde_json::Value| -> i64 {
            let a: Action = serde_json::from_value(v).unwrap();
            host.apply(Ctx::user(), a).unwrap().result.result["id"]
                .as_i64()
                .unwrap_or(0)
        };
        let chq = act(json!({"action": "account.create", "name": "Chequing", "kind": "asset"}));
        let food = act(json!({"action": "account.create", "name": "Groceries", "kind": "expense"}));
        let pay = act(json!({"action": "account.create", "name": "Salary", "kind": "income"}));
        for (date, cents, cat) in [
            ("2026-10-15", 420_000, pay),
            ("2026-10-20", -9_000, food),
            ("2026-11-15", 420_000, pay),
            ("2026-11-20", -15_000, food),
        ] {
            act(
                json!({"action": "transaction.create", "date": date, "payee": "x", "account_id": chq, "amount_cents": cents, "category_id": cat}),
            );
        }
        host.command(
            Ctx::user(),
            "budget",
            "set_target",
            json!({"category_id": food, "kind": "percent", "value": 4}),
        )
        .unwrap();
    }
    let cfg = || Config {
        book: dir.join("book.sqlite"),
        config_dir: dir.join("config"),
        port: 0,
        book_named: false,
    };
    let opts = |page: &str, steps| Options {
        page: Some(page.into()),
        themes: vec![Theme::Light, Theme::Dark],
        width: 1000,
        // Tall enough for the budget page's whole-month card.
        height: 1200,
        wait: Duration::from_millis(800),
        out_dir: dir.join("shots"),
        steps,
    };
    let steps = parse_steps(&json!([{"fill": {"text": "Groceries target", "value": "5"}}, {"wait": 400}, {"shot": "edited"}])).unwrap();
    let shot = screenshot(cfg(), opts("budget", steps)).await.unwrap();
    assert!(shot.page_errors.is_empty(), "{:?}", shot.page_errors);
    assert!(shot.overflow.is_empty(), "{:?}", shot.overflow);
    assert_eq!(shot.steps.len(), 1, "{:?}", shot.steps);

    let steps = parse_steps(
        &json!([{"click": "Groceries", "plugin": "spending-chart"}, {"shot": "hidden"}]),
    )
    .unwrap();
    let shot = screenshot(cfg(), opts("spending", steps)).await.unwrap();
    assert!(shot.page_errors.is_empty(), "{:?}", shot.page_errors);
    assert!(shot.overflow.is_empty(), "{:?}", shot.overflow);
    std::fs::remove_dir_all(&dir).unwrap();
}
