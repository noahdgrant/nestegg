use std::path::PathBuf;

use nestegg_core::{Action, Book, Ctx, UndoTarget};
use nestegg_plugins::{Host, install_defaults};
use serde_json::{Value, json};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("nestegg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn act(host: &mut Host, v: Value) -> Value {
    let action: Action = serde_json::from_value(v).unwrap();
    host.apply(Ctx::user(), action).unwrap().result.result
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap()
}

const NOV: &str = "\
Date,Description,Amount
2026-11-02,NO FRILLS #3412 TORONTO,-87.43
2026-11-05,SHELL C01234,-52.10
2026-11-09,NO FRILLS #3412 TORONTO,-64.20
2026-11-15,PAYROLL ACME CORP,\"2,500.00\"
";

const DEC: &str = "\
Date,Description,Amount
2026-11-15,PAYROLL ACME CORP,\"2,500.00\"
2026-12-01,NO FRILLS #0099 MARKHAM,-91.00
2026-12-03,SHELL C09999,-48.00
2026-12-04,MYSTERY SHOP,-12.00
";

fn setup(name: &str) -> (TempDir, Host, i64, i64, i64, i64) {
    let dir = TempDir::new(name);
    install_defaults(&dir.0).unwrap();
    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    let chq = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    ));
    let food = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Groceries", "kind": "expense"}),
    ));
    let gas = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Gas", "kind": "expense"}),
    ));
    let pay = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Salary", "kind": "income"}),
    ));
    (dir, host, chq, food, gas, pay)
}

fn review(host: &mut Host, cmd: &str, args: Value) -> Value {
    let out = host
        .command(Ctx::user(), "import-review", cmd, args)
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    out.result
}

#[test]
fn import_classify_review_approve() {
    let (_d, mut host, chq, food, gas, pay) = setup("flow");
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});

    // First import: nothing to learn from yet.
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    assert_eq!(out.result.result["created"].as_array().unwrap().len(), 4);

    let list = review(&mut host, "list", json!({}));
    assert_eq!(list.as_array().unwrap().len(), 4);
    assert!(list[0]["suggestion"].is_null());

    // Categorize them by hand through the review queue.
    for item in list.as_array().unwrap() {
        let payee = item["payee"].as_str().unwrap();
        let cat = if payee.contains("NO FRILLS") {
            food
        } else if payee.contains("SHELL") {
            gas
        } else {
            pay
        };
        review(
            &mut host,
            "approve",
            json!({"transaction_id": item["transaction_id"], "category_id": cat}),
        );
    }
    assert_eq!(
        review(&mut host, "list", json!({}))
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Second import reuses the saved mapping; the payroll row is a duplicate.
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "dec.csv", DEC, json!({}))
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    assert_eq!(out.result.result["skipped"], 1);

    let list = review(&mut host, "list", json!({}));
    let by_payee = |p: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|i| i["payee"].as_str().unwrap().starts_with(p))
            .unwrap()
            .clone()
    };
    // Different store number and city: still matched by normalized payee.
    let frills = by_payee("NO FRILLS");
    assert_eq!(frills["suggestion"]["category_id"], food);
    assert_eq!(by_payee("SHELL")["suggestion"]["category_id"], gas);
    assert!(by_payee("MYSTERY")["suggestion"].is_null());

    // Groceries: 2 past examples via the looser payee match (0.47); Gas: 1 exact (0.33).
    let done = review(&mut host, "approve_all", json!({"min_confidence": 0.4}));
    assert_eq!(done["approved"], 1);
    assert_eq!(done["still_pending"], 2);

    let rows = host
        .book()
        .query("SELECT category_name FROM v_transactions WHERE payee LIKE 'NO FRILLS #0099%'")
        .unwrap()
        .rows;
    assert_eq!(rows[0]["category_name"], "Groceries");
}

#[test]
fn undo_reverses_an_import_and_everything_plugins_did_with_it() {
    let (_d, mut host, chq, _, _, _) = setup("undo");
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    host.import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert_eq!(
        review(&mut host, "list", json!({}))
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let undone = host.book().undo(&Ctx::user(), UndoTarget::Last).unwrap();
    // The import, the saved mapping and 4 review-queue entries.
    assert_eq!(undone.len(), 6);
    assert_eq!(
        review(&mut host, "list", json!({}))
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let n = host
        .book()
        .query("SELECT COUNT(*) AS n FROM transactions")
        .unwrap()
        .rows[0]["n"]
        .clone();
    assert_eq!(n, 0);
}

/// How often the book in this file was saved: SQLite counts it in the header.
fn saves(book: &std::path::Path) -> u32 {
    let header = std::fs::read(book).unwrap();
    u32::from_be_bytes(header[24..28].try_into().unwrap())
}

/// A host with the default plugins on a book in a file, and one account.
fn host_on_file(dir: &std::path::Path) -> (PathBuf, Host, i64) {
    let plugins = dir.join("plugins");
    install_defaults(&plugins).unwrap();
    let path = dir.join("book.sqlite");
    let mut host = Host::load(Book::open(&path).unwrap(), &plugins, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    let chq = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    ));
    (path, host, chq)
}

#[test]
fn an_import_and_what_plugins_do_with_it_are_saved_once() {
    let dir = TempDir::new("one-save");
    let (path, mut host, chq) = host_on_file(&dir.0);
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let before = saves(&path);
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert!(out.changed);
    assert_eq!(saves(&path), before + 1);

    // The same from the action that an agent or a plugin can use.
    act(
        &mut host,
        json!({"action": "import.rows", "account_id": chq, "file_name": "x", "parser": "manual",
               "rows": [{"date": "2026-12-01", "amount_cents": -100},
                        {"date": "2026-12-02", "amount_cents": -200}]}),
    );
    assert_eq!(saves(&path), before + 2);
    drop(host);

    let mut book = Book::open(&path).unwrap();
    let count = |book: &Book, what: &str| {
        book.query(&format!("SELECT COUNT(*) AS n FROM {what}"))
            .unwrap()
            .rows[0]["n"]
            .clone()
    };
    assert_eq!(count(&book, "transactions"), 6);
    assert_eq!(count(&book, "import_review_pending"), 6);
    // One undo for each import: its rows, the review queue, the saved mapping.
    book.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(count(&book, "transactions"), 4);
    assert_eq!(count(&book, "import_review_pending"), 4);
    book.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(count(&book, "transactions"), 0);
    assert_eq!(count(&book, "plugin_data"), 0);
}

#[test]
fn an_import_that_fails_in_the_middle_saves_nothing() {
    let dir = TempDir::new("failed-import");
    let (path, mut host, chq) = host_on_file(&dir.0);
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let before = std::fs::read(&path).unwrap();
    // The parser has saved the mapping by the time it reads the third row.
    let broken = NOV.replace("-64.20", "sixty");
    let err = host
        .import_file(
            Ctx::user(),
            chq,
            "generic-csv",
            "nov.csv",
            &broken,
            mapping.clone(),
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("sixty"), "{err}");
    assert!(std::fs::read(&path).unwrap() == before, "the book changed");

    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert_eq!(out.result.result["created"].as_array().unwrap().len(), 4);
}

#[test]
fn a_plugin_that_fails_to_react_is_reported_and_the_import_is_kept() {
    let dir = TempDir::new("failed-reaction");
    write_plugin(
        &dir.0.join("plugins"),
        "clumsy",
        json!({"id": "clumsy", "name": "Clumsy", "events": ["transaction.imported"]}),
        "plugin.onEvent = () => { throw new Error('oops'); };",
    );
    let (path, mut host, chq) = host_on_file(&dir.0);
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert_eq!(out.plugin_errors.len(), 1);
    assert_eq!(out.plugin_errors[0].plugin_id, "clumsy");
    drop(host);
    let rows = Book::open(&path)
        .unwrap()
        .query("SELECT COUNT(*) AS n FROM import_review_pending")
        .unwrap()
        .rows;
    assert_eq!(rows[0]["n"], 4);
}

#[test]
fn parser_explains_missing_mapping() {
    let (_d, mut host, chq, _, _, _) = setup("nomap");
    let err = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, json!({}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("No column mapping"), "{err}");
    assert!(err.contains("Description"), "{err}");
}

fn write_plugin(dir: &std::path::Path, id: &str, manifest: Value, js: &str) {
    let d = dir.join(id);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(d.join("main.js"), js).unwrap();
}

#[test]
fn sandbox_enforces_permissions_tables_and_time() {
    let dir = TempDir::new("sandbox");
    write_plugin(
        &dir.0,
        "sneaky",
        json!({"id": "sneaky", "name": "Sneaky", "kinds": ["command"]}),
        r#"
        plugin.commands.write = () => nestegg.action("account.create", {name: "X", kind: "asset"});
        plugin.commands.raw = () => nestegg.query("SELECT * FROM accounts");
        plugin.commands.other = () => nestegg.query("SELECT * FROM plugin_data");
        plugin.commands.view = () => nestegg.query("SELECT COUNT(*) AS n FROM v_accounts")[0].n;
        plugin.commands.spin = () => { for (;;) {} };
        plugin.commands.env = () => typeof require + typeof fetch + typeof process;
        "#,
    );
    write_plugin(
        &dir.0,
        "broken",
        json!({"id": "broken", "name": "Broken"}),
        "this is not js",
    );

    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert_eq!(host.problems.len(), 1);
    assert_eq!(host.problems[0].plugin_id, "broken");

    let mut run = |c: &str| host.command(Ctx::user(), "sneaky", c, json!({}));
    let e = run("write").unwrap_err().to_string();
    assert!(e.contains("no permission"), "{e}");
    assert!(run("raw").is_err());
    assert!(run("other").is_err());
    assert_eq!(run("view").unwrap().result, 1);
    assert_eq!(run("env").unwrap().result, "undefinedundefinedundefined");
    let start = std::time::Instant::now();
    assert!(run("spin").is_err());
    assert!(start.elapsed().as_secs() < 10);
    // Still usable after an interrupted call.
    assert_eq!(run("view").unwrap().result, 1);
}

const SUGGESTION_VIEW: &str = "SELECT CAST(key AS INTEGER) AS transaction_id, json_extract(value_json, '$.category_id') AS category_id, 'Rule' AS category_name, json_extract(value_json, '$.confidence') AS confidence, 'rule' AS reason FROM plugin_data WHERE plugin_id = 'rules' AND collection = 's'";

#[test]
fn review_works_with_no_classifier_installed() {
    let dir = TempDir::new("noclassifier");
    install_defaults(&dir.0).unwrap();
    std::fs::remove_dir_all(dir.0.join("history-classifier")).unwrap();
    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    let chq = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    ));
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    host.import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();

    let list = review(&mut host, "list", json!({}));
    assert_eq!(list.as_array().unwrap().len(), 4);
    assert!(list[0]["suggestion"].is_null());
    // The interface view exists and is empty, with the columns consumers asked for.
    let cols = host.book().columns_of("i_suggestions").unwrap();
    assert_eq!(cols[0], "source");
    assert!(cols.contains(&"confidence".to_string()));
}

#[test]
fn several_providers_combine_and_the_most_confident_wins() {
    let (d, host, _, _, gas, _) = setup("providers");
    // A second classifier: a rule that is very sure everything is Gas.
    write_plugin(
        &d.0,
        "rules",
        json!({"id": "rules", "name": "Rules", "kinds": ["classifier"],
               "events": ["transaction.imported"],
               "views": {"s": SUGGESTION_VIEW}, "provides": {"suggestions": "s"}}),
        &format!(
            "plugin.onEvent = (n, p) => {{ for (const id of p.transaction_ids) \
             nestegg.db.put('s', String(id), {{category_id: {gas}, confidence: 0.99}}); }};"
        ),
    );
    drop(host);
    let mut host = Host::load(Book::open_in_memory().unwrap(), &d.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    let chq = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    ));
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    host.import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();

    let sources = host
        .book()
        .query("SELECT DISTINCT source FROM i_suggestions")
        .unwrap()
        .rows;
    assert_eq!(sources.len(), 1); // history has nothing to learn from yet
    let list = review(&mut host, "list", json!({}));
    assert_eq!(list[0]["suggestion"]["source"], "rules");
    assert_eq!(list[0]["suggestion"]["confidence"], 0.99);
}

#[test]
fn provider_missing_columns_is_reported_and_left_out() {
    let dir = TempDir::new("badprovider");
    install_defaults(&dir.0).unwrap();
    write_plugin(
        &dir.0,
        "thin",
        json!({"id": "thin", "name": "Thin", "views": {"s": "SELECT 1 AS transaction_id"},
               "provides": {"suggestions": "s"}}),
        "",
    );
    let host = Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert_eq!(host.problems.len(), 1, "{:?}", host.problems);
    assert_eq!(host.problems[0].plugin_id, "thin");
    assert!(host.problems[0].message.contains("lacks columns"));
    let n = host
        .book()
        .query("SELECT COUNT(*) AS n FROM i_suggestions")
        .unwrap()
        .rows[0]["n"]
        .clone();
    assert_eq!(n, 0);
}

#[test]
fn a_used_column_named_source_is_reported() {
    let dir = TempDir::new("sourcecol");
    install_defaults(&dir.0).unwrap();
    write_plugin(
        &dir.0,
        "reader",
        json!({"id": "reader", "name": "Reader", "uses": {"suggestions": ["transaction_id", "source"]},
               "views": {"r": "SELECT 1 AS x"}}),
        "",
    );
    let host = Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert_eq!(host.problems.len(), 1, "{:?}", host.problems);
    assert_eq!(host.problems[0].plugin_id, "reader");
    assert!(host.problems[0].message.contains("rename the column"));
    // The interface still works, with source naming the provider.
    host.book()
        .query("SELECT source, transaction_id FROM i_suggestions")
        .unwrap();
}

#[test]
fn outcome_reports_whether_anything_changed() {
    let (_d, mut host, chq, food, _, _) = setup("changed");
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert!(out.changed);
    let list = host
        .command(Ctx::user(), "import-review", "list", json!({}))
        .unwrap();
    assert!(!list.changed, "a read-only command must not report changes");
    let id = list.result[0]["transaction_id"].clone();
    let ok = host
        .command(
            Ctx::user(),
            "import-review",
            "approve",
            json!({"transaction_id": id, "category_id": food}),
        )
        .unwrap();
    assert!(ok.changed);
}

#[test]
fn categorizing_one_refreshes_suggestions_for_similar_payees() {
    let (_d, mut host, chq, food, _, _) = setup("refresh");
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    host.import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();

    let frills = |host: &mut Host| -> Vec<Value> {
        review(host, "list", json!({}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["payee"].as_str().unwrap().starts_with("NO FRILLS"))
            .cloned()
            .collect()
    };
    let pending = frills(&mut host);
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().all(|i| i["suggestion"].is_null()));

    review(
        &mut host,
        "approve",
        json!({"transaction_id": pending[0]["transaction_id"], "category_id": food}),
    );
    let pending = frills(&mut host);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["suggestion"]["category_id"], food);

    // Undoing the approval also undoes the refreshed suggestion.
    host.book().undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert!(frills(&mut host).iter().all(|i| i["suggestion"].is_null()));
}

#[test]
fn dry_run_includes_plugin_reactions_and_saves_nothing() {
    let (_d, mut host, chq, food, _, _) = setup("dry");
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let preview = host
        .import_file(
            Ctx {
                dry_run: true,
                ..Ctx::user()
            },
            chq,
            "generic-csv",
            "nov.csv",
            NOV,
            mapping.clone(),
        )
        .unwrap();
    assert!(preview.dry_run && !preview.changed);
    assert_eq!(
        preview.result.result["created"].as_array().unwrap().len(),
        4
    );
    let count = |host: &mut Host, sql: &str| host.book().query(sql).unwrap().rows[0]["n"].clone();
    assert_eq!(
        count(&mut host, "SELECT COUNT(*) AS n FROM transactions"),
        0
    );
    assert_eq!(count(&mut host, "SELECT COUNT(*) AS n FROM plugin_data"), 0);
    assert_eq!(
        count(&mut host, "SELECT COUNT(*) AS n FROM changes"),
        4,
        "only the 4 account.create"
    );

    host.import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    let list = review(&mut host, "list", json!({}));
    let items: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["payee"].as_str().unwrap().starts_with("NO FRILLS"))
        .map(|i| json!({"transaction_id": i["transaction_id"], "category_id": food}))
        .collect();
    let out = host
        .command(
            Ctx {
                dry_run: true,
                ..Ctx::user()
            },
            "import-review",
            "approve",
            json!({"items": items}),
        )
        .unwrap();
    assert!(out.dry_run);
    assert_eq!(out.result["approved"].as_array().unwrap().len(), 2);
    assert_eq!(
        review(&mut host, "list", json!({}))
            .as_array()
            .unwrap()
            .len(),
        4,
        "dry run kept the queue"
    );

    // The same bulk approve for real.
    review(&mut host, "approve", json!({"items": items}));
    assert_eq!(
        review(&mut host, "list", json!({}))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn page_scripts_are_syntax_checked() {
    let dir = TempDir::new("pages");
    write_plugin(
        &dir.0,
        "page",
        json!({"id": "page", "name": "Page", "ui": "index.html"}),
        "plugin.commands.ok = () => 1;",
    );
    let m = dir.0.join("page");
    std::fs::write(m.join("index.html"), "<script src=\"a.js\"></script>").unwrap();
    std::fs::write(
        m.join("good.js"),
        "const x = 1;\nfunction f() { return x; }\n",
    )
    .unwrap();
    std::fs::write(
        m.join("module.js"),
        "import { a } from './good.js';\nexport const b = a;\n",
    )
    .unwrap();
    std::fs::write(m.join("bad.js"), "const x = 1;\nconst = 2;\n").unwrap();
    let host = Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    let problems = nestegg_plugins::check_page_scripts(host.get("page").unwrap());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("bad.js:2:"), "{problems:?}");
}

#[test]
fn budget_targets_follow_income_and_month_overrides() {
    let (_d, mut host, chq, food, gas, pay) = setup("budget");
    let txn = |host: &mut Host, date: &str, cents: i64, cat: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": date, "payee": "x", "account_id": chq, "amount_cents": cents, "category_id": cat}),
        );
    };
    txn(&mut host, "2026-11-15", 420_000, pay);
    txn(&mut host, "2026-11-20", -8_000, food);
    txn(&mut host, "2026-12-15", 500_000, pay);
    txn(&mut host, "2026-12-02", -12_345, food);

    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(
                Ctx {
                    group_id: Some("b".into()),
                    ..Ctx::new("agent")
                },
                "budget",
                cmd,
                args,
            )
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    let amount = |host: &mut Host, month: &str, cat: i64| -> Value {
        let rows = host
            .book()
            .query(&format!("SELECT amount_cents FROM budget_amounts WHERE month = '{month}' AND category_id = {cat}"))
            .unwrap()
            .rows;
        rows.first()
            .map(|r| r["amount_cents"].clone())
            .unwrap_or(Value::Null)
    };

    budget(
        &mut host,
        "set_target",
        json!({"category_id": food, "kind": "percent", "value": 4}),
    )
    .unwrap();
    budget(
        &mut host,
        "set_target",
        json!({"category_id": gas, "kind": "fixed", "value": 6000}),
    )
    .unwrap();
    // The default base is last month's income: Dec is 4% of Nov's $4,200.
    assert_eq!(amount(&mut host, "2026-12", food), 16_800);
    assert_eq!(amount(&mut host, "2026-11", food), 0, "no income in Oct");
    assert_eq!(amount(&mut host, "2026-12", gas), 6000);

    budget(&mut host, "set_income", json!({"base": "this_month"})).unwrap();
    assert_eq!(amount(&mut host, "2026-12", food), 20_000);
    assert_eq!(amount(&mut host, "2026-11", food), 16_800);

    // One month only: a planned income, a different percent, and no gas budget.
    budget(
        &mut host,
        "set_income",
        json!({"month": "2026-12", "base": "planned", "planned_cents": 600_000}),
    )
    .unwrap();
    budget(
        &mut host,
        "set_target",
        json!({"category_id": food, "kind": "percent", "value": 5, "month": "2026-12"}),
    )
    .unwrap();
    budget(
        &mut host,
        "set_target",
        json!({"category_id": gas, "kind": "none", "month": "2026-12"}),
    )
    .unwrap();
    assert_eq!(amount(&mut host, "2026-12", food), 30_000);
    assert_eq!(amount(&mut host, "2026-12", gas), Value::Null);
    assert_eq!(amount(&mut host, "2026-11", gas), 6000);

    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    assert_eq!(s["income_base"], "planned");
    assert_eq!(s["income_base_this_month_only"], true);
    assert_eq!(s["base_cents"], 600_000);
    assert_eq!(s["income_actual_cents"], 500_000);
    assert_eq!(s["budgeted_cents"], 30_000);
    assert_eq!(s["unbudgeted_cents"], 570_000);
    let groceries = s["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category_id"] == food)
        .unwrap();
    assert_eq!(groceries["spent_cents"], 12_345);
    assert_eq!(groceries["this_month_only"], true);

    // Clearing the month's override falls back to the every-month target.
    budget(
        &mut host,
        "clear_target",
        json!({"category_id": food, "month": "2026-12"}),
    )
    .unwrap();
    assert_eq!(amount(&mut host, "2026-12", food), 24_000);

    // Only spending categories, and only sensible values.
    let err = budget(
        &mut host,
        "set_target",
        json!({"category_id": pay, "kind": "fixed", "value": 1}),
    )
    .unwrap_err();
    assert!(err.contains("an income account"), "{err}");
    let err = budget(
        &mut host,
        "set_target",
        json!({"category_id": food, "kind": "percent", "value": 150}),
    )
    .unwrap_err();
    assert!(err.contains("between 0 and 100"), "{err}");
    let err = budget(
        &mut host,
        "set_target",
        json!({"category_id": food, "kind": "none"}),
    )
    .unwrap_err();
    assert!(err.contains("clear_target"), "{err}");

    // All of it is one undo group.
    host.book()
        .undo(&Ctx::user(), UndoTarget::Group("b".into()))
        .unwrap();
    assert_eq!(amount(&mut host, "2026-12", food), Value::Null);
}

#[test]
fn budget_targets_groups_ranges_and_savings() {
    let (_d, mut host, chq, _food, _gas, pay) = setup("budget-groups");
    let account = |host: &mut Host, name: &str, kind: &str, parent: Option<i64>| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": kind, "parent_id": parent}),
        ))
    };
    let fixed = account(&mut host, "Fixed costs", "expense", None);
    let rent = account(&mut host, "Rent", "expense", Some(fixed));
    let phone = account(&mut host, "Phone", "expense", Some(fixed));
    let fun = account(&mut host, "Guilt-free", "expense", None);
    let dining = account(&mut host, "Dining", "expense", Some(fun));
    let emergency = account(&mut host, "Emergency fund", "asset", None);
    let invest = account(&mut host, "Investments", "asset", None);
    let tfsa = account(&mut host, "TFSA", "asset", Some(invest));
    let rrsp = account(&mut host, "RRSP", "asset", Some(invest));

    let txn = |host: &mut Host, from: i64, cents: i64, to: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": "2026-12-10", "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        );
    };
    txn(&mut host, chq, 500_000, pay);
    txn(&mut host, chq, -200_000, rent);
    txn(&mut host, chq, -10_000, phone);
    txn(&mut host, chq, -30_000, dining);
    txn(&mut host, chq, -30_000, emergency);
    txn(&mut host, chq, -50_000, tfsa);
    // Moving money between two accounts in a group isn't new saving.
    txn(&mut host, tfsa, -20_000, rrsp);

    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(Ctx::new("agent"), "budget", cmd, args)
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    budget(&mut host, "set_income", json!({"base": "this_month"})).unwrap();
    let set = |host: &mut Host, cat: i64, value: f64, max: Option<f64>| {
        budget(
            host,
            "set_target",
            json!({"category_id": cat, "kind": "percent", "value": value, "max": max}),
        )
    };
    set(&mut host, fixed, 50.0, Some(60.0)).unwrap();
    set(&mut host, fun, 20.0, Some(35.0)).unwrap();
    set(&mut host, emergency, 5.0, Some(10.0)).unwrap();
    set(&mut host, invest, 10.0, None).unwrap();

    // A group and a category in it can't both have targets.
    let err = set(&mut host, rent, 40.0, None).unwrap_err();
    assert!(
        err.contains("inside Fixed costs, which has a target"),
        "{err}"
    );
    let err = set(&mut host, tfsa, 5.0, None).unwrap_err();
    assert!(err.contains("inside Investments"), "{err}");
    let solo = account(&mut host, "Gifts", "expense", None);
    let card = account(&mut host, "Cards", "expense", Some(solo));
    budget(
        &mut host,
        "set_target",
        json!({"category_id": card, "kind": "fixed", "value": 5000, "month": "2026-12"}),
    )
    .unwrap();
    let err = set(&mut host, solo, 1.0, None).unwrap_err();
    assert!(err.contains("Cards, inside Gifts, has a target"), "{err}");
    let err = set(&mut host, fun, 30.0, Some(20.0)).unwrap_err();
    assert!(err.contains("at least value"), "{err}");

    let row = host
        .book()
        .query(&format!(
            "SELECT amount_cents, max_cents FROM budget_amounts WHERE month = '2026-12' AND category_id = {fixed}"
        ))
        .unwrap()
        .rows
        .remove(0);
    assert_eq!(
        (row["amount_cents"].clone(), row["max_cents"].clone()),
        (json!(250_000), json!(300_000))
    );

    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    let find = |list: &str, id: i64| -> Value {
        s[list]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["category_id"] == id)
            .cloned()
            .unwrap()
    };
    let f = find("categories", fixed);
    assert_eq!(f["group"], true);
    assert_eq!(f["spent_cents"], 210_000, "rent and phone");
    assert_eq!(f["max_cents"], 300_000);
    assert_eq!(find("categories", rent)["within"], fixed);
    assert_eq!(find("categories", rent)["depth"], 1);
    assert_eq!(find("saving", emergency)["saved_cents"], 30_000);
    assert_eq!(find("saving", invest)["saved_cents"], 50_000);
    assert_eq!(find("saving", tfsa)["within"], invest);

    // Budgeted: 50% + 20% + the $50 card; saving: 5% + 10% of $5,000.
    assert_eq!(s["budgeted_cents"], 250_000 + 100_000 + 5_000);
    assert_eq!(s["budgeted_max_cents"], 300_000 + 175_000 + 5_000);
    assert_eq!(s["saving_target_cents"], 25_000 + 50_000);
    assert_eq!(s["saved_cents"], 80_000);
    assert_eq!(s["spent_cents"], 240_000);
    assert_eq!(s["unbudgeted_cents"], 500_000 - 355_000 - 75_000);

    // Income accounts still can't have targets.
    let err = set(&mut host, pay, 1.0, None).unwrap_err();
    assert!(err.contains("an income account"), "{err}");
}

#[test]
fn a_budget_plan_sets_up_groups_and_categories_can_be_sorted_into_them() {
    let (_d, mut host, chq, food, gas, _pay) = setup("budget-plans");
    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(
                Ctx {
                    group_id: Some("plan".into()),
                    ..Ctx::new("user")
                },
                "budget",
                cmd,
                args,
            )
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    let p = budget(&mut host, "plans", json!({})).unwrap();
    let ids: Vec<&str> = p["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["plan_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "fifty-thirty-twenty",
            "conscious-spending-plan",
            "pay-yourself-first"
        ]
    );
    assert!(p["applied"].is_null());

    let applied = budget(
        &mut host,
        "apply_plan",
        json!({"plan_id": "conscious-spending-plan"}),
    )
    .unwrap();
    assert_eq!(
        applied["created"],
        json!([
            "Fixed costs",
            "Investments",
            "Savings goals",
            "Guilt-free spending"
        ])
    );
    let fixed = applied["groups"]["Fixed costs"].as_i64().unwrap();
    let invest = applied["groups"]["Investments"].as_i64().unwrap();
    let kinds = host
        .book()
        .query(&format!(
            "SELECT kind FROM v_accounts WHERE id IN ({fixed}, {invest}) ORDER BY kind"
        ))
        .unwrap()
        .rows;
    assert_eq!(kinds[0]["kind"], "asset");
    assert_eq!(kinds[1]["kind"], "expense");
    let target = |host: &mut Host, id: i64| {
        host.book()
            .query(&format!(
                "SELECT value, max FROM budget_amounts WHERE category_id = {id} LIMIT 1"
            ))
            .unwrap()
            .rows
            .remove(0)
    };
    assert_eq!(target(&mut host, fixed)["value"], 50);
    assert_eq!(target(&mut host, fixed)["max"], 60);

    // Applying it again reuses the groups.
    let again = budget(
        &mut host,
        "apply_plan",
        json!({"plan_id": "conscious-spending-plan"}),
    )
    .unwrap();
    assert_eq!(again["created"], json!([]));
    assert_eq!(again["groups"]["Fixed costs"], fixed);

    // Sorting a category into a group clears its own target.
    budget(
        &mut host,
        "set_target",
        json!({"category_id": gas, "kind": "fixed", "value": 6000}),
    )
    .unwrap();
    let moved = budget(
        &mut host,
        "assign",
        json!({"category_id": gas, "group_id": fixed}),
    )
    .unwrap();
    assert_eq!(moved["cleared_target"], true);
    budget(
        &mut host,
        "assign",
        json!({"category_id": food, "group_id": fixed}),
    )
    .unwrap();
    let paths = host
        .book()
        .query(&format!(
            "SELECT path FROM v_accounts WHERE parent_id = {fixed} ORDER BY path"
        ))
        .unwrap()
        .rows;
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0]["path"], "Fixed costs:Gas");
    let err = budget(
        &mut host,
        "assign",
        json!({"category_id": chq, "group_id": fixed}),
    )
    .unwrap_err();
    assert!(err.contains("can't go in Fixed costs"), "{err}");
    let err = budget(&mut host, "apply_plan", json!({"plan_id": "nope"})).unwrap_err();
    assert!(err.contains("plans: "), "{err}");

    let p = budget(&mut host, "plans", json!({})).unwrap();
    assert_eq!(p["applied"]["plan_id"], "conscious-spending-plan");

    // One undo removes the plan, its groups and the moves.
    host.book()
        .undo(&Ctx::user(), UndoTarget::Group("plan".into()))
        .unwrap();
    let left = host
        .book()
        .query("SELECT COUNT(*) AS n FROM v_accounts WHERE name = 'Fixed costs'")
        .unwrap()
        .rows;
    assert_eq!(left[0]["n"], 0);
}

#[test]
fn a_custom_plan_can_be_saved_changed_applied_and_deleted() {
    let (_d, mut host, _chq, _food, _gas, _pay) = setup("custom-plans");
    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(Ctx::user(), "budget", cmd, args)
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    let items = json!([
        {"item": "Fixed costs", "side": "spending", "kind": "percent", "value": 50, "max": 60},
        {"item": "Investments", "side": "saving", "value": 10},
        {"item": "Guilt-free spending", "side": "spending", "value": 10},
        {"item": "Giving", "side": "spending", "value": 10, "about": "Charity and gifts"},
        {"item": "Car", "side": "saving", "kind": "fixed", "value": 25000}
    ]);
    let saved = budget(
        &mut host,
        "save_plan",
        json!({"name": "Our plan", "description": "CSP with giving", "items": items}),
    )
    .unwrap();
    let id = saved["plan_id"].as_str().unwrap().to_string();
    assert_eq!(id, "custom-our-plan");

    let p = budget(&mut host, "plans", json!({})).unwrap();
    let mine = p["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["plan_id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(mine["custom"], true);
    assert!(mine["credit"].is_null());
    assert_eq!(mine["items"].as_array().unwrap().len(), 5);
    assert_eq!(mine["items"][1]["kind"], "percent");
    assert_eq!(mine["items"][4]["kind"], "fixed");
    // Plugin plans give the same shape.
    let csp = p["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["plan_id"] == "conscious-spending-plan")
        .unwrap();
    assert_eq!(csp["items"][0]["kind"], "percent");
    assert_eq!(csp["items"][0]["value"], 50);
    assert_eq!(csp["items"][0]["max"], 60);
    assert!(csp["credit"].as_str().unwrap().contains("Ramit Sethi"));

    let applied = budget(&mut host, "apply_plan", json!({"plan_id": id})).unwrap();
    assert_eq!(applied["created"].as_array().unwrap().len(), 5);
    let car = applied["groups"]["Car"].as_i64().unwrap();
    let giving = applied["groups"]["Giving"].as_i64().unwrap();
    let row = |host: &mut Host, id: i64| {
        host.book()
            .query(&format!(
                "SELECT kind, value FROM budget_amounts WHERE category_id = {id} LIMIT 1"
            ))
            .unwrap()
            .rows
            .remove(0)
    };
    assert_eq!(row(&mut host, car)["kind"], "fixed");
    assert_eq!(row(&mut host, car)["value"], 25000);
    assert_eq!(row(&mut host, giving)["kind"], "percent");
    assert_eq!(row(&mut host, giving)["value"], 10);

    // Changing it keeps the id; a second plan with the same name gets its own.
    let changed = budget(
        &mut host,
        "save_plan",
        json!({"plan_id": id, "name": "Our plan", "items": [
            {"item": "Giving", "side": "spending", "value": 12}
        ]}),
    )
    .unwrap();
    assert_eq!(changed["plan_id"], id.as_str());
    let other = budget(
        &mut host,
        "save_plan",
        json!({"name": "Our plan", "items": [{"item": "A", "side": "spending", "value": 1}]}),
    )
    .unwrap();
    assert_eq!(other["plan_id"], "custom-our-plan-2");

    // Mistakes are explained.
    let bad = |host: &mut Host, items: Value| {
        budget(host, "save_plan", json!({"name": "Bad", "items": items})).unwrap_err()
    };
    let err = bad(&mut host, json!([]));
    assert!(err.contains("at least one part"), "{err}");
    let err = bad(
        &mut host,
        json!([{"item": "A", "side": "spending", "value": 70},
               {"item": "B", "side": "saving", "value": 40}]),
    );
    assert!(err.contains("keep them at 100% or less"), "{err}");
    let err = bad(
        &mut host,
        json!([{"item": "A", "side": "spending", "value": 1},
               {"item": "a", "side": "saving", "value": 1}]),
    );
    assert!(err.contains("two parts are called"), "{err}");
    let err = bad(
        &mut host,
        json!([{"item": "A", "side": "elsewhere", "value": 1}]),
    );
    assert!(err.contains("side must be"), "{err}");
    let err = budget(
        &mut host,
        "save_plan",
        json!({"plan_id": "pay-yourself-first", "name": "X", "items": [
            {"item": "A", "side": "spending", "value": 1}
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("comes from a plugin"), "{err}");
    let err = budget(
        &mut host,
        "delete_plan",
        json!({"plan_id": "pay-yourself-first"}),
    )
    .unwrap_err();
    assert!(!err.is_empty());

    budget(
        &mut host,
        "delete_plan",
        json!({"plan_id": "custom-our-plan-2"}),
    )
    .unwrap();
    let p = budget(&mut host, "plans", json!({})).unwrap();
    let ids: Vec<&str> = p["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["plan_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"custom-our-plan"));
    assert!(!ids.contains(&"custom-our-plan-2"));
}

#[test]
fn a_budget_can_cover_only_some_accounts() {
    let (_d, mut host, joint, food, gas, pay) = setup("budget-accounts");
    let account = |host: &mut Host, name: &str, kind: &str| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": kind}),
        ))
    };
    let mine = account(&mut host, "My chequing", "asset");
    let joint_savings = account(&mut host, "Joint savings", "asset");
    let my_savings = account(&mut host, "My savings", "asset");
    let txn = |host: &mut Host, from: i64, cents: i64, to: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": "2026-12-10", "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        );
    };
    txn(&mut host, joint, 400_000, pay);
    txn(&mut host, mine, 100_000, pay);
    txn(&mut host, joint, -30_000, food);
    txn(&mut host, mine, -5_000, gas);
    txn(&mut host, joint, -50_000, joint_savings);
    txn(&mut host, mine, -20_000, my_savings);
    // Money from my account into the joint one isn't joint income.
    txn(&mut host, mine, -10_000, joint);

    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(Ctx::user(), "budget", cmd, args)
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    budget(&mut host, "set_income", json!({"base": "this_month"})).unwrap();
    budget(
        &mut host,
        "set_target",
        json!({"category_id": food, "kind": "percent", "value": 10}),
    )
    .unwrap();
    let a = budget(&mut host, "accounts", json!({})).unwrap();
    assert_eq!(a["chosen"], false);
    assert!(
        a["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["covered"] == true)
    );

    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    assert_eq!(s["income_actual_cents"], 500_000);
    assert_eq!(s["spent_cents"], 35_000);

    let err = budget(&mut host, "set_accounts", json!({"account_ids": [pay]})).unwrap_err();
    assert!(err.contains("an income account"), "{err}");
    let err = budget(&mut host, "set_accounts", json!({"account_ids": []})).unwrap_err();
    assert!(err.contains("at least one"), "{err}");

    let a = budget(
        &mut host,
        "set_accounts",
        json!({"account_ids": [joint, joint_savings]}),
    )
    .unwrap();
    assert_eq!(a["chosen"], true);
    let covered: Vec<i64> = a["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["covered"] == true)
        .map(|x| x["id"].as_i64().unwrap())
        .collect();
    assert_eq!(covered.len(), 2);

    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    assert_eq!(s["income_actual_cents"], 400_000);
    assert_eq!(s["base_cents"], 400_000);
    assert_eq!(s["spent_cents"], 30_000);
    let food_row = s["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category_id"] == food)
        .unwrap()
        .clone();
    assert_eq!(food_row["amount_cents"], 40_000);
    let saving: Vec<&str> = s["saving"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(saving.contains(&"Joint savings"), "{saving:?}");
    assert!(!saving.contains(&"My savings"), "{saving:?}");
    assert!(!saving.contains(&"My chequing"), "{saving:?}");

    // Other plugins see which accounts are covered.
    let rows = host
        .book()
        .query("SELECT account_id FROM i_budget_accounts WHERE chosen = 1 ORDER BY account_id")
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 2);

    // A plan's saving groups join the covered accounts.
    let applied = budget(
        &mut host,
        "apply_plan",
        json!({"plan_id": "pay-yourself-first"}),
    )
    .unwrap();
    let group = applied["groups"]["Long-term savings"].as_i64().unwrap();
    let a = budget(&mut host, "accounts", json!({})).unwrap();
    assert!(a["ids"].as_array().unwrap().contains(&json!(group)));

    let a = budget(&mut host, "set_accounts", json!({"account_ids": null})).unwrap();
    assert_eq!(a["chosen"], false);
    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    assert_eq!(s["spent_cents"], 35_000);
}

#[test]
fn transfers_across_the_budgets_edge_count_as_chosen() {
    let (_d, mut host, joint, food, _gas, pay) = setup("budget-crossings");
    let account = |host: &mut Host, name: &str, kind: &str| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": kind}),
        ))
    };
    let mine = account(&mut host, "My chequing", "asset");
    let fun = account(&mut host, "Fun money", "expense");
    let contrib = account(&mut host, "From my account", "income");
    let txn = |host: &mut Host, day: &str, from: i64, cents: i64, to: i64| -> i64 {
        id(&act(
            host,
            json!({"action": "transaction.create", "date": format!("2026-12-{day}"), "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        ))
    };
    txn(&mut host, "01", joint, 400_000, pay);
    txn(&mut host, "02", joint, -30_000, food);
    txn(&mut host, "03", joint, -40_000, mine); // fun money
    let payback = txn(&mut host, "04", joint, -150_000, mine); // paying me back
    txn(&mut host, "05", mine, -100_000, joint); // into the joint account
    let grocery = txn(&mut host, "06", mine, -5_000, food);

    let budget = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(Ctx::user(), "budget", cmd, args)
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    let summary = |host: &mut Host| {
        let s = budget(host, "summary", json!({"month": "2026-12"})).unwrap();
        (
            s["spent_cents"].as_i64().unwrap(),
            s["income_actual_cents"].as_i64().unwrap(),
        )
    };
    // Nothing crosses an edge until the budget covers only some accounts.
    let x = budget(&mut host, "crossings", json!({})).unwrap();
    assert_eq!(x["crossings"], json!([]));

    budget(&mut host, "set_accounts", json!({"account_ids": [joint]})).unwrap();
    let x = budget(&mut host, "crossings", json!({"month": "2026-12"})).unwrap();
    let list = x["crossings"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["direction"], "out");
    assert_eq!(list[0]["amount_cents"], 40_000);
    assert_eq!(list[0]["account_name"], "My chequing");
    assert_eq!(list[0]["budget_account_name"], "Chequing");
    assert!(list[0]["category_id"].is_null());
    assert_eq!(list[2]["direction"], "in");
    assert_eq!(summary(&mut host), (30_000, 400_000));

    // Money to my account is fun money, except the payback.
    budget(
        &mut host,
        "set_crossing_rule",
        json!({"account_id": mine, "out": fun}),
    )
    .unwrap();
    assert_eq!(summary(&mut host), (220_000, 400_000));
    budget(
        &mut host,
        "set_crossing",
        json!({"transaction_id": payback, "category_id": null}),
    )
    .unwrap();
    assert_eq!(summary(&mut host), (70_000, 400_000));
    let s = budget(&mut host, "summary", json!({"month": "2026-12"})).unwrap();
    let fun_row = s["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category_id"] == fun)
        .unwrap()
        .clone();
    assert_eq!(fun_row["spent_cents"], 40_000);
    let x = budget(&mut host, "crossings", json!({"month": "2026-12"})).unwrap();
    assert_eq!(x["crossings"][0]["category_name"], "Fun money");
    assert_eq!(x["crossings"][1]["overridden"], true);
    assert!(x["crossings"][1]["category_id"].is_null());
    // Following the rule again, then not.
    budget(
        &mut host,
        "set_crossing",
        json!({"transaction_id": payback}),
    )
    .unwrap();
    assert_eq!(summary(&mut host), (220_000, 400_000));
    budget(
        &mut host,
        "set_crossing",
        json!({"transaction_id": payback, "category_id": null}),
    )
    .unwrap();

    // Money from my account can count as income.
    budget(
        &mut host,
        "set_crossing_rule",
        json!({"account_id": mine, "out": fun, "in": contrib}),
    )
    .unwrap();
    assert_eq!(summary(&mut host), (70_000, 500_000));

    // The Spending page sees it the same way.
    let rows = host
        .book()
        .query(&format!(
            "SELECT SUM(value_cents) AS c FROM i_budget_postings WHERE account_id = {fun}"
        ))
        .unwrap()
        .rows;
    assert_eq!(rows[0]["c"], 40_000);

    let err = budget(
        &mut host,
        "set_crossing_rule",
        json!({"account_id": joint, "out": fun}),
    )
    .unwrap_err();
    assert!(err.contains("one of the budget's accounts"), "{err}");
    let err = budget(
        &mut host,
        "set_crossing_rule",
        json!({"account_id": mine, "out": contrib}),
    )
    .unwrap_err();
    assert!(err.contains("isn't a spending category"), "{err}");
    let err = budget(
        &mut host,
        "set_crossing",
        json!({"transaction_id": grocery, "category_id": fun}),
    )
    .unwrap_err();
    assert!(err.contains("isn't a transfer between"), "{err}");

    // Balances don't change: the transfers are still transfers.
    let bal = host
        .book()
        .query(&format!(
            "SELECT balance_cents FROM v_balances WHERE account_id = {mine}"
        ))
        .unwrap()
        .rows;
    assert_eq!(bal[0]["balance_cents"], 40_000 + 150_000 - 100_000 - 5_000);

    budget(&mut host, "set_crossing_rule", json!({"account_id": mine})).unwrap();
    assert_eq!(summary(&mut host), (30_000, 400_000));
}

#[test]
fn value_changes_and_opening_balances_are_not_saving() {
    let (_d, mut host, chq, _food, _gas, pay) = setup("budget-equity");
    let account = |host: &mut Host, name: &str, kind: &str| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": kind}),
        ))
    };
    let tfsa = account(&mut host, "TFSA", "asset");
    let changes = account(&mut host, "Investment value changes", "equity");
    let txn = |host: &mut Host, from: i64, cents: i64, to: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": "2026-12-10", "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        );
    };
    txn(&mut host, chq, 400_000, pay);
    txn(&mut host, chq, -50_000, tfsa);
    txn(&mut host, tfsa, 3_000_000, changes);
    let out = host
        .command(
            Ctx::user(),
            "budget",
            "set_target",
            json!({"category_id": tfsa, "kind": "fixed", "value": 50_000}),
        )
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    let s = host
        .command(
            Ctx::user(),
            "budget",
            "summary",
            json!({"month": "2026-12"}),
        )
        .unwrap()
        .result;
    let row = s["saving"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category_id"] == tfsa)
        .unwrap()
        .clone();
    assert_eq!(row["saved_cents"], 50_000);
    assert_eq!(s["saved_cents"], 50_000);
}

#[test]
fn investments_track_contributions_value_growth_and_room() {
    let (_d, mut host, chq, _food, _gas, _pay) = setup("investments");
    let account = |host: &mut Host, name: &str| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": "asset"}),
        ))
    };
    let tfsa = account(&mut host, "Wealthsimple");
    let old = account(&mut host, "Old brokerage");
    let txn = |host: &mut Host, date: &str, from: i64, cents: i64, to: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": date, "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        );
    };
    txn(&mut host, "2026-01-10", chq, -320_000, old);
    txn(&mut host, "2026-07-31", old, -320_000, tfsa); // moved, not contributed
    txn(&mut host, "2026-11-17", chq, -50_000, tfsa);

    let inv = |host: &mut Host, cmd: &str, args: Value| -> Result<Value, String> {
        let out = host
            .command(Ctx::user(), "investments", cmd, args)
            .map_err(|e| e.to_string())?;
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        Ok(out.result)
    };
    let o = inv(&mut host, "overview", json!({})).unwrap();
    assert_eq!(o["accounts"], json!([]));
    assert!(
        o["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == tfsa)
    );

    for a in [tfsa, old] {
        inv(
            &mut host,
            "set_account",
            json!({"account_id": a, "type": "tfsa", "owner": "Alex"}),
        )
        .unwrap();
    }
    inv(
        &mut host,
        "set_account",
        json!({"account_id": tfsa, "before_cents": 1_000_000}),
    )
    .unwrap();
    let r = inv(
        &mut host,
        "update_value",
        json!({"account_id": tfsa, "value_cents": 2_814_560, "date": "2026-12-07"}),
    )
    .unwrap();
    assert_eq!(r["change_cents"], 2_814_560 - 370_000);
    let again = inv(
        &mut host,
        "update_value",
        json!({"account_id": tfsa, "value_cents": 2_814_560, "date": "2026-12-07"}),
    )
    .unwrap();
    assert_eq!(again["change_cents"], 0);
    let eq = host
        .book()
        .query("SELECT COUNT(*) AS n FROM v_accounts WHERE kind = 'equity' AND name = 'Investment value changes'")
        .unwrap()
        .rows;
    assert_eq!(eq[0]["n"], 1);

    inv(
        &mut host,
        "set_room",
        json!({"owner": "Alex", "type": "tfsa", "year": 2026, "room_cents": 700_000}),
    )
    .unwrap();
    let o = inv(&mut host, "overview", json!({})).unwrap();
    let ws = o["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["account_id"] == tfsa)
        .unwrap()
        .clone();
    assert_eq!(ws["contributed_cents"], 370_000);
    assert_eq!(ws["net_cents"], 1_370_000);
    assert_eq!(ws["value_cents"], 2_814_560);
    assert_eq!(ws["growth_cents"], 2_814_560 - 1_370_000);
    assert_eq!(ws["type_name"], "TFSA");
    assert_eq!(ws["last_value_update"], "2026-12-07");
    let old_brokerage = o["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["account_id"] == old)
        .unwrap()
        .clone();
    assert_eq!(old_brokerage["value_cents"], 0);
    assert_eq!(old_brokerage["net_cents"], 0);
    assert_eq!(o["totals"]["net_cents"], 1_370_000);
    assert_eq!(o["totals"]["value_cents"], 2_814_560);
    // Room: January's and November's contributions; the July move is free.
    assert_eq!(o["room"][0]["used_cents"], 370_000);
    assert_eq!(o["room"][0]["left_cents"], 330_000);
    let h = &o["history"];
    let months = h["months"].as_array().unwrap();
    assert_eq!(months[0], "2026-01");
    let last = months.len() - 1;
    assert_eq!(h["total"][last], 2_814_560);
    assert_eq!(h["net"][last], 1_370_000);

    let err = inv(
        &mut host,
        "set_room",
        json!({"owner": "Alex", "type": "non_registered", "year": 2026, "room_cents": 1}),
    )
    .unwrap_err();
    assert!(err.contains("room is for"), "{err}");
    let err = inv(
        &mut host,
        "update_value",
        json!({"account_id": chq, "value_cents": 1}),
    )
    .unwrap_err();
    assert!(err.contains("add it first"), "{err}");
    inv(&mut host, "remove_account", json!({"account_id": old})).unwrap();
    let o = inv(&mut host, "overview", json!({})).unwrap();
    assert_eq!(o["accounts"].as_array().unwrap().len(), 1);
}

#[test]
fn a_transfer_imported_from_both_accounts_becomes_one() {
    let (_d, mut host, chq, _food, _gas, _pay) = setup("transfers");
    let visa = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Visa", "kind": "liability"}),
    ));
    let savings = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Savings", "kind": "asset"}),
    ));
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let chq_csv = "Date,Description,Amount\n\
        2026-12-01,VISA PAYMENT,-500.00\n\
        2026-12-02,NO FRILLS,-87.43\n\
        2026-12-03,TO SAVINGS,-100.00\n\
        2026-12-03,TO SAVINGS,-100.00\n";
    let visa_csv = "Date,Description,Amount\n\
        2026-12-03,PAYMENT THANK YOU,500.00\n\
        2026-12-04,SHELL,-60.00\n";
    let savings_csv = "Date,Description,Amount\n2026-12-03,FROM CHEQUING,100.00\n";
    let import = |host: &mut Host, account: i64, name: &str, csv: &str| {
        let out = host
            .import_file(
                Ctx::user(),
                account,
                "generic-csv",
                name,
                csv,
                mapping.clone(),
            )
            .unwrap();
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    };
    import(&mut host, chq, "chq.csv", chq_csv);
    import(&mut host, visa, "visa.csv", visa_csv);
    import(&mut host, savings, "savings.csv", savings_csv);

    let balance = |host: &mut Host, account: i64| {
        host.book()
            .query(&format!(
                "SELECT balance_cents FROM v_balances WHERE account_id = {account}"
            ))
            .unwrap()
            .rows[0]["balance_cents"]
            .as_i64()
            .unwrap()
    };
    // The payment is one transfer, so the card shows it once.
    assert_eq!(balance(&mut host, visa), 50_000 - 6_000);
    let transfers = host
        .book()
        .query(
            "SELECT COUNT(DISTINCT transaction_id) AS n FROM v_transactions WHERE is_transfer = 1",
        )
        .unwrap()
        .rows[0]["n"]
        .clone();
    assert_eq!(
        transfers, 1,
        "two identical savings transfers match one entry: left alone"
    );

    // The review queue lists each entry once.
    let list = review(&mut host, "list", json!({}));
    let ids: Vec<i64> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["transaction_id"].as_i64().unwrap())
        .collect();
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(ids, unique);
    assert_eq!(ids.len(), 7 - 1, "the card's copy of the payment is gone");

    let found = host
        .command(Ctx::user(), "transfer-matcher", "find", json!({}))
        .unwrap()
        .result;
    assert_eq!(found["pairs"], json!([]));
    assert_eq!(found["ambiguous"].as_array().unwrap().len(), 3);

    // Re-importing the card's CSV doesn't bring the copy back.
    import(&mut host, visa, "visa.csv", visa_csv);
    assert_eq!(balance(&mut host, visa), 50_000 - 6_000);
}

#[test]
fn a_turned_off_plugin_is_listed_but_doesnt_run() {
    let dir = TempDir::new("off");
    install_defaults(&dir.0).unwrap();
    let off = std::collections::BTreeSet::from([
        "import-review".to_string(),
        "history-classifier".to_string(),
    ]);
    let mut host = Host::load(Book::open_in_memory().unwrap(), &dir.0, &off).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    assert!(host.plugins().all(|p| !off.contains(&p.manifest.id)));
    let names: Vec<&str> = host.turned_off.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["History classifier", "Import review"]);

    let err = host
        .command(Ctx::user(), "import-review", "list", json!({}))
        .unwrap_err();
    assert!(err.to_string().contains("is turned off"), "{err}");

    // Without the classifier and review queue, an import just lands.
    let chq = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    ));
    let mapping = json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}});
    let out = host
        .import_file(Ctx::user(), chq, "generic-csv", "nov.csv", NOV, mapping)
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);

    host.reload(&dir.0, &Default::default()).unwrap();
    assert!(host.turned_off.is_empty());
    assert!(
        host.command(Ctx::user(), "import-review", "list", json!({}))
            .is_ok()
    );
}

/// SQLite stops a query that expands views and subqueries too far ("VIEWs
/// and/or subqueries nested too deep"), counting a view again for every
/// mention. The default plugins' views and queries must use at most half of
/// the limit, so plugins built on them still fit.
#[test]
fn default_plugin_queries_leave_room_under_sqlites_expansion_limit() {
    let (_d, mut host, joint, food, _gas, pay) = setup("expansion-limit");
    let account = |host: &mut Host, name: &str, kind: &str| {
        id(&act(
            host,
            json!({"action": "account.create", "name": name, "kind": kind}),
        ))
    };
    let mine = account(&mut host, "My chequing", "asset");
    let fun = account(&mut host, "Fun money", "expense");
    let tfsa = account(&mut host, "TFSA", "asset");
    let txn = |host: &mut Host, from: i64, cents: i64, to: i64| {
        act(
            host,
            json!({"action": "transaction.create", "date": "2026-12-01", "payee": "x", "account_id": from, "amount_cents": cents, "category_id": to}),
        );
    };
    txn(&mut host, joint, 400_000, pay);
    txn(&mut host, joint, -30_000, food);
    txn(&mut host, joint, -40_000, mine);
    txn(&mut host, joint, -50_000, tfsa);
    let run = |host: &mut Host, plugin: &str, cmd: &str, args: Value| {
        let out = host.command(Ctx::user(), plugin, cmd, args).unwrap();
        assert!(
            out.plugin_errors.is_empty(),
            "{cmd}: {:?}",
            out.plugin_errors
        );
    };
    // The most expansive setup: some accounts chosen, crossings, targets.
    run(
        &mut host,
        "budget",
        "set_accounts",
        json!({"account_ids": [joint, tfsa]}),
    );
    run(
        &mut host,
        "budget",
        "set_crossing_rule",
        json!({"account_id": mine, "out": fun}),
    );
    run(
        &mut host,
        "budget",
        "set_target",
        json!({"category_id": food, "kind": "percent", "value": 10}),
    );
    run(
        &mut host,
        "budget",
        "set_target",
        json!({"category_id": tfsa, "kind": "fixed", "value": 50_000}),
    );
    run(
        &mut host,
        "investments",
        "set_account",
        json!({"account_id": tfsa, "type": "tfsa", "owner": "Me"}),
    );

    host.book().set_expansion_limit(500).unwrap();
    run(&mut host, "budget", "summary", json!({"month": "2026-12"}));
    run(
        &mut host,
        "budget",
        "crossings",
        json!({"month": "2026-12"}),
    );
    run(&mut host, "investments", "overview", json!({}));
    run(&mut host, "goals", "overview", json!({}));
    let views = host.book().published_views().unwrap();
    assert!(views.iter().any(|v| v == "i_budget_postings"), "{views:?}");
    for v in views {
        host.book()
            .query(&format!("SELECT * FROM {v}"))
            .unwrap_or_else(|e| panic!("{v}: {e}"));
    }
    // The spending chart's heaviest query.
    host.book()
        .query(
            "SELECT month, SUM(amount_cents) FROM (
               SELECT b.month, b.category_id, MAX(COALESCE(b.max_cents, b.amount_cents)) AS amount_cents
               FROM i_budget_amounts b JOIN v_accounts a ON a.id = b.category_id AND a.kind = 'expense'
               GROUP BY 1, 2) GROUP BY 1",
        )
        .unwrap();
    // The spending chart's whole-month card.
    host.book()
        .query(
            "WITH RECURSIVE
               sub(top, id) AS (
                 SELECT id, id FROM v_accounts
                 UNION ALL SELECT sub.top, a.id FROM v_accounts a JOIN sub ON a.parent_id = sub.id
               ),
               per AS MATERIALIZED (
                 SELECT p.account_id, SUM(p.value_cents) AS cents FROM i_budget_postings p
                 WHERE substr(p.date, 1, 7) = '2026-12' AND NOT EXISTS (
                   SELECT 1 FROM v_postings e WHERE e.transaction_id = p.transaction_id AND e.account_kind = 'equity')
                 GROUP BY p.account_id
               ),
               amt AS (
                 SELECT category_id,
                   COALESCE(MAX(CASE WHEN source = 'budget' THEN amount_cents END), MAX(amount_cents)) AS amount_cents
                 FROM i_budget_amounts WHERE month = '2026-12' GROUP BY category_id
               )
             SELECT a.id, amt.amount_cents,
               (SELECT SUM(per.cents) FROM sub JOIN per ON per.account_id = sub.id WHERE sub.top = a.id) AS actual_cents
             FROM amt JOIN v_accounts a ON a.id = amt.category_id",
        )
        .unwrap();
    host.book()
        .query("SELECT month, base_cents, income_cents FROM i_budget_months")
        .unwrap();
}

#[test]
fn a_goal_spreads_what_is_left_over_the_months_before_its_date() {
    let (_d, mut host, chq, _food, _gas, pay) = setup("goals");
    let savings = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Savings", "kind": "asset"}),
    ));
    act(
        &mut host,
        json!({"action": "transaction.create", "date": "2026-01-02", "payee": "x", "account_id": chq, "amount_cents": 500_000, "category_id": pay}),
    );
    act(
        &mut host,
        json!({"action": "transaction.create", "date": "2026-01-03", "payee": "x", "account_id": chq, "amount_cents": -30_000, "category_id": savings}),
    );
    let run = |host: &mut Host, plugin: &str, cmd: &str, args: Value| -> Value {
        let out = host.command(Ctx::user(), plugin, cmd, args).unwrap();
        assert!(
            out.plugin_errors.is_empty(),
            "{cmd}: {:?}",
            out.plugin_errors
        );
        out.result
    };
    let q = host
        .book()
        .query("SELECT strftime('%Y-%m', 'now') AS month, date('now', 'start of month', '+4 months') AS due")
        .unwrap();
    let month = q.rows[0]["month"].as_str().unwrap().to_string();
    let due = q.rows[0]["due"].as_str().unwrap().to_string();

    // Due on the 1st, four months out: this month and the next three.
    let g = run(
        &mut host,
        "goals",
        "save_goal",
        json!({"name": "Wedding", "target_cents": 200_000, "due": due, "account_id": savings, "saved_cents": 20_000}),
    );
    let gid = g["goal_id"].as_str().unwrap().to_string();
    let o = run(&mut host, "goals", "overview", json!({}));
    let goal = &o["goals"][0];
    assert_eq!(goal["months_left"], 4);
    assert_eq!(goal["left_cents"], 180_000);
    assert_eq!(goal["monthly_cents"], 45_000);
    assert_eq!(goal["status"], "saving");
    assert_eq!(goal["account_name"], "Savings");
    assert_eq!(o["accounts"][0]["balance_cents"], 30_000);
    assert_eq!(o["accounts"][0]["free_cents"], 10_000);

    // Setting more aside lowers what's left to save each month.
    run(
        &mut host,
        "goals",
        "add_to_goal",
        json!({"goal_id": gid, "amount_cents": 20_000}),
    );
    let o = run(&mut host, "goals", "overview", json!({}));
    assert_eq!(o["goals"][0]["monthly_cents"], 40_000);
    let rows = host
        .book()
        .query("SELECT source, month, category_id, amount_cents FROM i_budget_amounts WHERE source = 'goals'")
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["category_id"], savings);

    // The budget uses it as the account's saving target...
    let saving_row = |host: &mut Host| {
        let s = run(host, "budget", "summary", json!({"month": month}));
        let row = s["saving"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["category_id"] == savings)
            .unwrap()
            .clone();
        (row, s["saving_target_cents"].clone())
    };
    let (row, total) = saving_row(&mut host);
    assert_eq!(row["kind"], "provided");
    assert_eq!(row["amount_cents"], 40_000);
    assert_eq!(total, 40_000);

    // ...unless it has a target of its own.
    run(
        &mut host,
        "budget",
        "set_target",
        json!({"category_id": savings, "kind": "fixed", "value": 25_000}),
    );
    let (row, total) = saving_row(&mut host);
    assert_eq!(row["kind"], "fixed");
    assert_eq!(row["amount_cents"], 25_000);
    assert_eq!(row["provided_cents"], 40_000);
    assert_eq!(total, 25_000);

    // A goal with everything set aside asks for nothing more.
    run(
        &mut host,
        "goals",
        "add_to_goal",
        json!({"goal_id": gid, "amount_cents": 160_000}),
    );
    let o = run(&mut host, "goals", "overview", json!({}));
    assert_eq!(o["goals"][0]["status"], "done");
    assert_eq!(o["goals"][0]["monthly_cents"], 0);
    run(&mut host, "goals", "delete_goal", json!({"goal_id": gid}));
    let o = run(&mut host, "goals", "overview", json!({}));
    assert_eq!(o["goals"], json!([]));
}

#[test]
fn default_plugin_pages_have_no_syntax_errors() {
    let (_d, host, ..) = setup("default-pages");
    let mut checked = 0;
    for m in host.plugins() {
        let problems = nestegg_plugins::check_page_scripts(m);
        assert!(problems.is_empty(), "{}: {problems:?}", m.manifest.id);
        checked += 1;
    }
    assert_eq!(checked, nestegg_plugins::DEFAULT_PLUGINS.len());
}

/// A plugin that stores notes, first as {text}, from data version 1 as
/// {body, words}. Its migrate counts how often it runs.
fn notes_plugin(dir: &std::path::Path, data_version: u32, migrate: &str) {
    write_plugin(
        dir,
        "notes",
        json!({"id": "notes", "name": "Notes", "data_version": data_version}),
        &format!(
            r#"
plugin.commands.add = ({{ key, text }}) => nestegg.db.put("notes", key, {{ text }});
plugin.commands.get = ({{ key }}) => nestegg.db.get("notes", key);
plugin.commands.meta = () => nestegg.db.get("_nestegg", "data_version");
plugin.commands.poke = () => nestegg.db.put("_nestegg", "data_version", 99);
{migrate}
"#
        ),
    );
}

const NOTES_MIGRATE: &str = r#"
plugin.migrate = (from, to) => {
  if (from < 1) {
    for (const d of nestegg.db.list("notes")) {
      nestegg.db.put("notes", d.key, { body: d.value.text, words: d.value.text.split(" ").length });
    }
  }
  const runs = nestegg.db.get("stats", "migrations") ?? 0;
  nestegg.db.put("stats", "migrations", runs + 1);
};
"#;

fn notes(host: &mut Host, cmd: &str, args: Value) -> Value {
    host.command(Ctx::user(), "notes", cmd, args)
        .unwrap()
        .result
}

#[test]
fn a_plugin_upgrades_its_data_once_as_one_undo_group() {
    let dir = TempDir::new("migrate");
    notes_plugin(&dir.0, 0, "");
    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    notes(
        &mut host,
        "add",
        json!({"key": "a", "text": "buy more eggs"}),
    );
    assert_eq!(notes(&mut host, "meta", json!({})), Value::Null);

    // A new version of the plugin stores notes differently.
    notes_plugin(&dir.0, 1, NOTES_MIGRATE);
    host.reload(&dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    assert_eq!(
        notes(&mut host, "get", json!({"key": "a"})),
        json!({"body": "buy more eggs", "words": 3})
    );
    assert_eq!(notes(&mut host, "meta", json!({})), json!(1));

    // Loading again doesn't migrate again.
    host.reload(&dir.0, &Default::default()).unwrap();
    let runs = host
        .book()
        .plugin_data_get("notes", "stats", "migrations")
        .unwrap();
    assert_eq!(runs, Some(json!(1)));

    // The migration is one undo group: undoing it brings back the old data
    // and version, so the next load upgrades it again.
    let undone = host.book().undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(undone.len(), 3, "the note, the run count and the version");
    assert_eq!(
        host.book().plugin_data_get("notes", "notes", "a").unwrap(),
        Some(json!({"text": "buy more eggs"}))
    );
    assert_eq!(
        host.book()
            .plugin_data_get("notes", "_nestegg", "data_version")
            .unwrap(),
        None
    );
    host.reload(&dir.0, &Default::default()).unwrap();
    assert_eq!(
        notes(&mut host, "get", json!({"key": "a"}))["words"],
        json!(3)
    );

    // A plugin can read its data version but not change it.
    let err = host
        .command(Ctx::user(), "notes", "poke", json!({}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("kept for Nestegg"), "{err}");
}

#[test]
fn a_failed_upgrade_changes_nothing_and_the_plugin_does_not_load() {
    let dir = TempDir::new("migrate-fail");
    notes_plugin(&dir.0, 0, "");
    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    notes(&mut host, "add", json!({"key": "a", "text": "eggs"}));
    notes(&mut host, "add", json!({"key": "b", "text": "milk"}));

    // It rewrites the first note, then fails on the second.
    notes_plugin(
        &dir.0,
        1,
        r#"plugin.migrate = () => {
          nestegg.db.put("notes", "a", { body: "eggs" });
          throw new Error("can't read note b");
        };"#,
    );
    host.reload(&dir.0, &Default::default()).unwrap();
    let p = &host.problems[0];
    assert_eq!(p.plugin_id, "notes");
    assert!(
        p.message
            .contains("from version 0 to 1 failed, so nothing was changed"),
        "{}",
        p.message
    );
    assert!(p.message.contains("can't read note b"), "{}", p.message);
    assert_eq!(
        host.book().plugin_data_get("notes", "notes", "a").unwrap(),
        Some(json!({"text": "eggs"}))
    );

    // No migrate at all is a problem too, and so is data newer than the plugin.
    notes_plugin(&dir.0, 1, "");
    host.reload(&dir.0, &Default::default()).unwrap();
    assert!(
        host.problems[0].message.contains("sets no plugin.migrate"),
        "{:?}",
        host.problems
    );
    notes_plugin(&dir.0, 2, NOTES_MIGRATE);
    host.reload(&dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    notes_plugin(&dir.0, 1, NOTES_MIGRATE);
    host.reload(&dir.0, &Default::default()).unwrap();
    assert!(
        host.problems[0].message.contains("newer than this copy"),
        "{:?}",
        host.problems
    );
}

#[test]
fn a_new_install_starts_at_its_data_version_without_migrating() {
    let dir = TempDir::new("migrate-new");
    notes_plugin(
        &dir.0,
        3,
        r#"plugin.migrate = () => { throw new Error("should not run"); };"#,
    );
    let mut host =
        Host::load(Book::open_in_memory().unwrap(), &dir.0, &Default::default()).unwrap();
    assert!(host.problems.is_empty(), "{:?}", host.problems);
    assert_eq!(notes(&mut host, "meta", json!({})), json!(3));
}

#[test]
fn a_csv_for_a_yen_account_is_read_in_whole_yen() {
    let (_d, mut host, _, _, _, _) = setup("csv-yen");
    let yen = id(&act(
        &mut host,
        json!({"action": "account.create", "name": "Japan", "kind": "asset", "currency": "JPY"}),
    ));
    act(
        &mut host,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "JPY", "rate": 0.0091}),
    );
    let csv = "Date,Description,Amount\n2026-11-02,RAMEN,-1500\n2026-11-03,ATM,\"20,000\"\n";
    let out = host
        .import_file(
            Ctx::user(),
            yen,
            "generic-csv",
            "jp.csv",
            csv,
            json!({"mapping": {"date": "Date", "amount": "Amount", "payee": "Description"}}),
        )
        .unwrap();
    assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
    let rows = host
        .book()
        .query(&format!(
            "SELECT amount_cents, value_cents FROM v_postings WHERE account_id = {yen} ORDER BY date"
        ))
        .unwrap()
        .rows;
    let got: Vec<(i64, i64)> = rows
        .iter()
        .map(|r| {
            (
                r["amount_cents"].as_i64().unwrap(),
                r["value_cents"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(got, [(-1500, -1365), (20000, 18200)]);
}

#[test]
fn percent_targets_that_add_up_to_all_of_the_income_use_exactly_the_income() {
    let (_d, mut host, _chq, _food, _gas, _pay) = setup("budget-cents");
    let mut cats = Vec::new();
    for name in ["A", "B", "C", "D", "E", "F"] {
        cats.push(id(&act(
            &mut host,
            json!({"action": "account.create", "name": name, "kind": "expense"}),
        )));
    }
    let mut run = |cmd: &str, args: Value| {
        let out = host.command(Ctx::user(), "budget", cmd, args).unwrap();
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        out.result
    };
    run(
        "set_income",
        json!({"base": "planned", "planned_cents": 869_898}),
    );
    // 10% of $8,698.98 is $869.898: rounded one by one, five of them and the
    // 50% come to a cent more than the income.
    for (cat, pct) in cats.iter().zip([50, 10, 10, 10, 10, 10]) {
        run(
            "set_target",
            json!({"category_id": cat, "kind": "percent", "value": pct}),
        );
    }
    let s = run("summary", json!({"month": "2026-12"}));
    assert_eq!(s["budgeted_cents"], 869_898);
    assert_eq!(s["unbudgeted_cents"], 0);
}

#[test]
fn budget_months_has_each_months_income_base_and_income_like_the_summary() {
    let (_d, mut host, chq, _food, _gas, pay) = setup("budget-months");
    for (date, cents) in [("2026-11-15", 400_000), ("2026-12-15", 250_000)] {
        act(
            &mut host,
            json!({"action": "transaction.create", "date": date, "payee": "Work", "account_id": chq, "amount_cents": cents, "category_id": pay}),
        );
    }
    let mut run = |cmd: &str, args: Value| {
        let out = host.command(Ctx::user(), "budget", cmd, args).unwrap();
        assert!(out.plugin_errors.is_empty(), "{:?}", out.plugin_errors);
        out.result
    };
    // Percent of last month's income, except December, which has a plan.
    run(
        "set_income",
        json!({"month": "2026-12", "base": "planned", "planned_cents": 500_000}),
    );
    let nov = run("summary", json!({"month": "2026-11"}));
    let dec = run("summary", json!({"month": "2026-12"}));
    let rows = host
        .book()
        .query("SELECT month, base_cents, income_cents FROM i_budget_months WHERE month IN ('2026-11', '2026-12') ORDER BY month")
        .unwrap()
        .rows;
    let pick = |s: &Value| json!([s["base_cents"], s["income_actual_cents"]]);
    let row = |i: usize| json!([rows[i]["base_cents"], rows[i]["income_cents"]]);
    assert_eq!(row(0), pick(&nov));
    assert_eq!(row(1), pick(&dec));
    assert_eq!(row(0), json!([0, 400_000]));
    assert_eq!(row(1), json!([500_000, 250_000]));
}
