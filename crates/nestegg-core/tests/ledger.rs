use nestegg_core::{Action, Book, Ctx, Error, UndoTarget};
use serde_json::{Value, json};

fn act(book: &mut Book, v: Value) -> Value {
    act_as(book, &Ctx::user(), v)
}

fn act_as(book: &mut Book, ctx: &Ctx, v: Value) -> Value {
    let action: Action = serde_json::from_value(v).expect("valid action json");
    book.apply(ctx, action).expect("action applies").result
}

fn try_act(book: &mut Book, v: Value) -> Result<Value, Error> {
    let action: Action = serde_json::from_value(v).expect("valid action json");
    book.apply(&Ctx::user(), action).map(|a| a.result)
}

fn account(book: &mut Book, name: &str, kind: &str) -> i64 {
    act(
        book,
        json!({"action": "account.create", "name": name, "kind": kind}),
    )["id"]
        .as_i64()
        .unwrap()
}

fn balance(book: &Book, id: i64) -> i64 {
    let r = book
        .query(&format!(
            "SELECT balance_cents FROM v_balances WHERE account_id = {id}"
        ))
        .unwrap();
    r.rows[0]["balance_cents"].as_i64().unwrap()
}

fn count(book: &Book, sql: &str) -> i64 {
    book.query(sql).unwrap().rows[0]["n"].as_i64().unwrap()
}

#[test]
fn simple_form_creates_balanced_postings() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    let food = account(&mut b, "Groceries", "expense");

    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01", "payee": "Store",
               "account_id": chq, "amount_cents": -4250, "category_id": food}),
    );

    assert_eq!(balance(&b, chq), -4250);
    assert_eq!(balance(&b, food), 4250);
    let row = &b.query("SELECT * FROM v_transactions").unwrap().rows[0];
    assert_eq!(row["category_name"], "Groceries");
    assert_eq!(row["is_transfer"], 0);
}

#[test]
fn missing_category_goes_to_uncategorized() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01",
               "account_id": chq, "amount_cents": -100}),
    );
    let unc = b.uncategorized_id().unwrap();
    assert_eq!(balance(&b, unc), 100);
}

#[test]
fn unbalanced_postings_are_rejected() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    let food = account(&mut b, "Groceries", "expense");
    let err = try_act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01", "postings": [
            {"account_id": chq, "amount_cents": -1000},
            {"account_id": food, "amount_cents": 999}
        ]}),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Invalid(m) if m.contains("sum to zero")));
    assert_eq!(count(&b, "SELECT COUNT(*) AS n FROM transactions"), 0);
}

#[test]
fn split_and_transfer_show_correctly_in_simple_view() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    let sav = account(&mut b, "Savings", "asset");
    let food = account(&mut b, "Groceries", "expense");
    let home = account(&mut b, "Home", "expense");

    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-02", "payee": "Costco", "postings": [
            {"account_id": chq, "amount_cents": -15000},
            {"account_id": food, "amount_cents": 9000},
            {"account_id": home, "amount_cents": 6000}
        ]}),
    );
    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-03", "payee": "Transfer",
               "account_id": chq, "amount_cents": -50000, "category_id": sav}),
    );

    let rows = b
        .query("SELECT account_name, category_name, is_transfer FROM v_transactions ORDER BY date, account_name")
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["category_name"], "Split");
    // The transfer appears in both accounts.
    assert_eq!(rows[1]["account_name"], "Chequing");
    assert_eq!(rows[1]["category_name"], "Savings");
    assert_eq!(rows[1]["is_transfer"], 1);
    assert_eq!(rows[2]["account_name"], "Savings");
    assert_eq!(rows[2]["category_name"], "Chequing");
}

#[test]
fn undo_reverses_create_update_and_delete() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    let food = account(&mut b, "Groceries", "expense");
    let dining = account(&mut b, "Dining", "expense");

    let id = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01", "payee": "Cafe",
               "account_id": chq, "amount_cents": -1200, "category_id": food}),
    )["id"]
        .as_i64()
        .unwrap();
    let original = b.transaction(id).unwrap();

    act(
        &mut b,
        json!({"action": "transaction.update", "id": id, "date": "2026-12-01", "payee": "Cafe",
               "account_id": chq, "amount_cents": -1200, "category_id": dining}),
    );
    assert_eq!(balance(&b, dining), 1200);

    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(b.transaction(id).unwrap(), original);
    assert_eq!(balance(&b, dining), 0);

    act(&mut b, json!({"action": "transaction.delete", "id": id}));
    assert!(b.transaction(id).is_err());
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(b.transaction(id).unwrap(), original);

    // Undo the original create; the account creates stay.
    let create_change = b
        .changes(100)
        .unwrap()
        .into_iter()
        .find(|c| c.action == "transaction.create")
        .unwrap();
    b.undo(&Ctx::user(), UndoTarget::Change(create_change.id))
        .unwrap();
    assert!(b.transaction(id).is_err());
    assert_eq!(balance(&b, chq), 0);
}

#[test]
fn group_undo_reverses_everything_in_the_group() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");

    let mut agent = Ctx::new("agent");
    agent.group_id = Some("req-1".into());
    let food = act_as(
        &mut b,
        &agent,
        json!({"action": "account.create", "name": "Groceries", "kind": "expense"}),
    )["id"]
        .as_i64()
        .unwrap();
    for amt in [-100, -200] {
        act_as(
            &mut b,
            &agent,
            json!({"action": "transaction.create", "date": "2026-12-01",
                   "account_id": chq, "amount_cents": amt, "category_id": food}),
        );
    }

    let undone = b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(undone.len(), 3);
    assert_eq!(count(&b, "SELECT COUNT(*) AS n FROM transactions"), 0);
    assert!(b.account(food).is_err());
    assert!(b.account(chq).is_ok());
}

#[test]
fn dry_run_leaves_no_trace() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset");
    let mut ctx = Ctx::user();
    ctx.dry_run = true;
    let applied = b
        .apply(
            &ctx,
            serde_json::from_value(json!({"action": "transaction.create", "date": "2026-12-01",
                   "account_id": chq, "amount_cents": -500}))
            .unwrap(),
        )
        .unwrap();
    assert!(applied.dry_run);
    assert_eq!(applied.result["postings"].as_array().unwrap().len(), 2);
    assert_eq!(count(&b, "SELECT COUNT(*) AS n FROM transactions"), 0);
    assert_eq!(count(&b, "SELECT COUNT(*) AS n FROM changes"), 1); // only the account create
}

#[test]
fn query_rejects_writes() {
    let b = Book::open_in_memory().unwrap();
    assert!(matches!(
        b.query("DELETE FROM accounts"),
        Err(Error::NotReadOnly)
    ));
    assert!(b.query("SELECT 1; DELETE FROM accounts").is_err());
    assert!(b.query("SELECT * FROM v_accounts").is_ok());
}

#[test]
fn system_account_cannot_be_archived_and_archived_accounts_reject_postings() {
    let mut b = Book::open_in_memory().unwrap();
    let unc = b.uncategorized_id().unwrap();
    assert!(try_act(&mut b, json!({"action": "account.archive", "id": unc})).is_err());

    let chq = account(&mut b, "Chequing", "asset");
    let old = account(&mut b, "Old", "expense");
    act(&mut b, json!({"action": "account.archive", "id": old}));
    let err = try_act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01",
               "account_id": chq, "amount_cents": -1, "category_id": old}),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Invalid(m) if m.contains("archived")));
}

#[test]
fn book_persists_to_file() {
    let dir = std::env::temp_dir().join(format!("nestegg-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.sqlite");
    {
        let mut b = Book::open(&path).unwrap();
        account(&mut b, "Chequing", "asset");
    }
    let b = Book::open(&path).unwrap();
    assert_eq!(
        count(
            &b,
            "SELECT COUNT(*) AS n FROM accounts WHERE name = 'Chequing'"
        ),
        1
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn other_connections_see_changes_but_not_identical_view_publishes() {
    let path = std::env::temp_dir().join(format!("nestegg-dv-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let watcher = Book::open(&path).unwrap();
    let mut writer = Book::open(&path).unwrap();
    writer.publish_view("demo_view", "SELECT 1 AS one").unwrap();
    let v0 = watcher.data_version().unwrap();

    writer.publish_view("demo_view", "SELECT 1 AS one").unwrap();
    assert_eq!(
        watcher.data_version().unwrap(),
        v0,
        "identical publish was written"
    );

    writer
        .apply(
            &Ctx::user(),
            serde_json::from_value(serde_json::json!(
            {"action": "account.create", "name": "Chequing", "kind": "asset"}))
            .unwrap(),
        )
        .unwrap();
    assert_ne!(watcher.data_version().unwrap(), v0);
    drop((watcher, writer));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn account_paths_tell_same_named_accounts_apart() {
    let mut book = Book::open_in_memory().unwrap();
    let income = act(
        &mut book,
        json!({"action": "account.create", "name": "Income", "kind": "income"}),
    )["id"]
        .as_i64()
        .unwrap();
    let interest = act(&mut book, json!({"action": "account.create", "name": "Interest", "kind": "income", "parent_id": income}))["id"].as_i64().unwrap();
    act(
        &mut book,
        json!({"action": "account.create", "name": "Chequing", "kind": "income", "parent_id": interest}),
    );
    account(&mut book, "Chequing", "asset");
    let rows = book
        .query("SELECT path FROM v_accounts ORDER BY path")
        .unwrap()
        .rows;
    let paths: Vec<&str> = rows.iter().map(|r| r["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        [
            "Chequing",
            "Income",
            "Income:Interest",
            "Income:Interest:Chequing",
            "Uncategorized"
        ]
    );
}

#[test]
fn all_or_nothing_rolls_back_on_error_or_dry_run() {
    let mut book = Book::open_in_memory().unwrap();
    let n = |book: &Book| {
        book.query("SELECT COUNT(*) AS n FROM v_accounts")
            .unwrap()
            .rows[0]["n"]
            .as_i64()
            .unwrap()
    };
    let create = |book: &mut Book, name: &str| -> Result<Value, Error> {
        let a: Action = serde_json::from_value(
            json!({"action": "account.create", "name": name, "kind": "asset"}),
        )
        .unwrap();
        Ok(book.apply(&Ctx::user(), a)?.result)
    };
    let r: Result<(), Error> = book.all_or_nothing(true, |b| {
        create(b, "A")?;
        create(b, " ")?; // empty name: fails
        Ok(())
    });
    assert!(r.is_err());
    assert_eq!(n(&book), 1, "only Uncategorized");
    book.all_or_nothing(false, |b| create(b, "A")).unwrap();
    assert_eq!(n(&book), 1, "a dry run keeps nothing");
    book.all_or_nothing(true, |b| create(b, "A")).unwrap();
    assert_eq!(n(&book), 2);
}

/// A book from when plugins were called mods: its data and undo log still work.
#[test]
fn a_book_from_before_plugins_were_renamed_keeps_its_plugin_data_and_undo() {
    let path = std::env::temp_dir().join(format!("nestegg-v5-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let mut b = Book::open(&path).unwrap();
        let ctx = Ctx::new("plugin:budget");
        for (key, n) in [("a", 1), ("b", 2)] {
            let action: Action = serde_json::from_value(json!({"action": "plugin.data.put",
                "plugin_id": "budget", "collection": "c", "key": key, "value": n}))
            .unwrap();
            b.apply(&ctx, action).unwrap();
        }
    }
    // Put it back the way schema V5 stored it.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"DROP VIEW v_balances; DROP VIEW v_rates; DROP VIEW v_accounts; DROP VIEW v_book;
           DROP VIEW v_currencies; DROP TABLE currencies;
           CREATE VIEW v_book AS SELECT 'USD' AS currency;
           CREATE VIEW v_accounts AS SELECT 1 AS id;
           CREATE VIEW v_rates AS SELECT 1 AS rate;
           CREATE VIEW v_balances AS SELECT 1 AS account_id;
           ALTER TABLE plugin_data RENAME COLUMN plugin_id TO mod_id;
           ALTER TABLE plugin_data RENAME TO mod_data;
           UPDATE changes SET actor = 'mod:budget', action = 'mod.data.put',
               args_json = replace(args_json, '"plugin_id":', '"mod_id":'),
               inverse_json = replace(replace(inverse_json, 'restore_plugin_data', 'restore_mod_data'), '"plugin_id":', '"mod_id":');
           PRAGMA user_version = 5;"#,
    )
    .unwrap();
    drop(conn);

    let mut b = Book::open(&path).unwrap();
    assert_eq!(
        b.plugin_data_get("budget", "c", "b").unwrap(),
        Some(json!(2))
    );
    let log = b.changes(10).unwrap();
    assert_eq!(log[0].actor, "plugin:budget");
    assert_eq!(log[0].action, "plugin.data.put");
    assert_eq!(log[0].args["plugin_id"], "budget");
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(b.plugin_data_get("budget", "c", "b").unwrap(), None);
    assert_eq!(
        b.plugin_data_get("budget", "c", "a").unwrap(),
        Some(json!(1))
    );
    drop(b);
    let _ = std::fs::remove_file(&path);
}
