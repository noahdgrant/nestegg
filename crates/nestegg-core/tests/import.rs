use nestegg_core::{Action, Applied, Book, Ctx, UndoTarget};
use serde_json::{Value, json};

fn apply(book: &mut Book, v: Value) -> Applied {
    let action: Action = serde_json::from_value(v).expect("valid action json");
    book.apply(&Ctx::user(), action).expect("action applies")
}

fn setup() -> (Book, i64, i64) {
    let mut b = Book::open_in_memory().unwrap();
    let chq = apply(
        &mut b,
        json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
    )
    .result["id"]
        .as_i64()
        .unwrap();
    let food = apply(
        &mut b,
        json!({"action": "account.create", "name": "Groceries", "kind": "expense"}),
    )
    .result["id"]
        .as_i64()
        .unwrap();
    (b, chq, food)
}

fn import(book: &mut Book, account: i64, rows: Value) -> Applied {
    apply(
        book,
        json!({"action": "import.rows", "account_id": account, "file_name": "bank.csv",
               "parser": "test", "rows": rows}),
    )
}

fn n(book: &Book, sql: &str) -> i64 {
    book.query(sql).unwrap().rows[0]["n"].as_i64().unwrap()
}

#[test]
fn import_creates_uncategorized_transactions_and_events() {
    let (mut b, chq, _) = setup();
    let a = import(
        &mut b,
        chq,
        json!([
            {"date": "2026-12-01", "amount_cents": -4250, "payee": "NO FRILLS #123"},
            {"date": "2026-12-02", "amount_cents": 250000, "payee": "PAYROLL"}
        ]),
    );
    assert_eq!(a.result["created"].as_array().unwrap().len(), 2);
    assert_eq!(a.events[0].name, "transaction.imported");
    assert_eq!(
        a.events[0].payload["transaction_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(a.events[1].name, "import.completed");
    assert_eq!(
        n(
            &b,
            "SELECT COUNT(*) AS n FROM v_transactions WHERE category_name = 'Uncategorized'"
        ),
        2
    );
}

#[test]
fn reimporting_overlapping_file_skips_duplicates_but_keeps_identical_rows() {
    let (mut b, chq, _) = setup();
    let coffee = json!({"date": "2026-12-01", "amount_cents": -500, "payee": "Cafe"});
    // Two identical coffees on the same day are two real transactions.
    import(&mut b, chq, json!([coffee, coffee]));
    let again = import(
        &mut b,
        chq,
        json!([coffee, coffee, {"date": "2026-12-03", "amount_cents": -900, "payee": "cafe "}]),
    );
    assert_eq!(again.result["skipped"], 2);
    assert_eq!(again.result["created"].as_array().unwrap().len(), 1);
    assert_eq!(n(&b, "SELECT COUNT(*) AS n FROM transactions"), 3);
}

#[test]
fn bank_ids_are_used_for_duplicates_when_present() {
    let (mut b, chq, _) = setup();
    import(
        &mut b,
        chq,
        json!([{"date": "2026-12-01", "amount_cents": -500, "payee": "A", "bank_id": "X1"}]),
    );
    // Same bank id, payee text changed by the bank: still a duplicate.
    let again = import(
        &mut b,
        chq,
        json!([{"date": "2026-12-01", "amount_cents": -500, "payee": "A INC", "bank_id": "X1"}]),
    );
    assert_eq!(again.result["skipped"], 1);
}

#[test]
fn undoing_an_import_removes_its_transactions_and_rows() {
    let (mut b, chq, _) = setup();
    import(
        &mut b,
        chq,
        json!([{"date": "2026-12-01", "amount_cents": -500, "payee": "A"}]),
    );
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(n(&b, "SELECT COUNT(*) AS n FROM transactions"), 0);
    assert_eq!(n(&b, "SELECT COUNT(*) AS n FROM import_rows"), 0);
    // And the same file can be imported again afterwards.
    let a = import(
        &mut b,
        chq,
        json!([{"date": "2026-12-01", "amount_cents": -500, "payee": "A"}]),
    );
    assert_eq!(a.result["created"].as_array().unwrap().len(), 1);
}

#[test]
fn set_category_moves_the_category_posting() {
    let (mut b, chq, food) = setup();
    let a = import(
        &mut b,
        chq,
        json!([{"date": "2026-12-01", "amount_cents": -500, "payee": "A"}]),
    );
    let id = a.result["created"][0].as_i64().unwrap();
    apply(
        &mut b,
        json!({"action": "transaction.set_category", "id": id, "category_id": food}),
    );
    let row = &b
        .query("SELECT category_name FROM v_transactions")
        .unwrap()
        .rows[0];
    assert_eq!(row["category_name"], "Groceries");
}

#[test]
fn set_category_refuses_splits() {
    let (mut b, chq, food) = setup();
    let home = apply(
        &mut b,
        json!({"action": "account.create", "name": "Home", "kind": "expense"}),
    )
    .result["id"]
        .as_i64()
        .unwrap();
    let id = apply(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-12-01", "postings": [
            {"account_id": chq, "amount_cents": -300},
            {"account_id": food, "amount_cents": 100},
            {"account_id": home, "amount_cents": 200}
        ]}),
    )
    .result["id"]
        .as_i64()
        .unwrap();
    let action: Action = serde_json::from_value(
        json!({"action": "transaction.set_category", "id": id, "category_id": food}),
    )
    .unwrap();
    assert!(b.apply(&Ctx::user(), action).is_err());
}

#[test]
fn plugin_data_put_and_delete_are_undoable() {
    let (mut b, _, _) = setup();
    apply(
        &mut b,
        json!({"action": "plugin.data.put", "plugin_id": "m", "collection": "c", "key": "k", "value": {"a": 1}}),
    );
    apply(
        &mut b,
        json!({"action": "plugin.data.put", "plugin_id": "m", "collection": "c", "key": "k", "value": {"a": 2}}),
    );
    assert_eq!(
        b.plugin_data_get("m", "c", "k").unwrap(),
        Some(json!({"a": 2}))
    );
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(
        b.plugin_data_get("m", "c", "k").unwrap(),
        Some(json!({"a": 1}))
    );
    apply(
        &mut b,
        json!({"action": "plugin.data.delete", "plugin_id": "m", "collection": "c", "key": "k"}),
    );
    assert_eq!(b.plugin_data_get("m", "c", "k").unwrap(), None);
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert_eq!(b.plugin_data_list("m", "c").unwrap().len(), 1);
}

#[test]
fn plugins_can_read_views_but_not_tables() {
    let (mut b, _, _) = setup();
    let r = b.query_views_only("SELECT * FROM v_accounts");
    assert!(r.is_ok(), "{:?}", r.err());
    assert!(b.query_views_only("SELECT * FROM accounts").is_err());
    assert!(b.query_views_only("SELECT * FROM plugin_data").is_err());

    apply(
        &mut b,
        json!({"action": "plugin.data.put", "plugin_id": "m", "collection": "c", "key": "k", "value": {"a": 7}}),
    );
    b.publish_view(
        "m_things",
        "SELECT key, json_extract(value_json, '$.a') AS a FROM plugin_data WHERE plugin_id = 'm' AND collection = 'c'",
    )
    .unwrap();
    let rows = b.query_views_only("SELECT a FROM m_things").unwrap().rows;
    assert_eq!(rows[0]["a"], 7);
    assert!(b.publish_view("accounts", "SELECT 1").is_err());
    assert!(b.publish_view("v_mine", "SELECT 1").is_err());
}

fn try_apply(book: &mut Book, v: Value) -> Result<Applied, String> {
    let action: Action = serde_json::from_value(v).expect("valid action json");
    book.apply(&Ctx::user(), action).map_err(|e| e.to_string())
}

fn account(book: &mut Book, name: &str, kind: &str, currency: Option<&str>) -> i64 {
    apply(
        book,
        json!({"action": "account.create", "name": name, "kind": kind, "currency": currency}),
    )
    .result["id"]
        .as_i64()
        .unwrap()
}

fn row(date: &str, cents: i64, payee: &str) -> Value {
    json!({"date": date, "amount_cents": cents, "payee": payee, "memo": null, "bank_id": null})
}

fn created(a: &Applied) -> i64 {
    a.result["created"][0].as_i64().unwrap()
}

/// (account_id, amount_cents, value_cents) of each posting, in order.
fn postings(book: &Book, txn: i64) -> Vec<(i64, i64, i64)> {
    book.query(&format!(
        "SELECT account_id, amount_cents, value_cents FROM v_postings WHERE transaction_id = {txn} ORDER BY posting_id"
    ))
    .unwrap()
    .rows
    .iter()
    .map(|r| {
        (
            r["account_id"].as_i64().unwrap(),
            r["amount_cents"].as_i64().unwrap(),
            r["value_cents"].as_i64().unwrap(),
        )
    })
    .collect()
}

#[test]
fn both_sides_of_a_transfer_merge_into_one_and_stay_merged() {
    let (mut b, chq, _) = setup();
    let visa = account(&mut b, "Visa", "liability", None);
    let paid = created(&import(
        &mut b,
        chq,
        json!([row("2026-12-01", -50_000, "VISA PAYMENT")]),
    ));
    let got = created(&import(
        &mut b,
        visa,
        json!([row("2026-12-02", 50_000, "PAYMENT THANK YOU")]),
    ));

    let r = apply(
        &mut b,
        json!({"action": "transaction.match_transfer", "id": paid, "other_id": got}),
    );
    assert_eq!(r.result["merged"], true);
    assert_eq!(
        postings(&b, paid),
        [(chq, -50_000, -50_000), (visa, 50_000, 50_000)]
    );
    assert_eq!(
        n(
            &b,
            &format!("SELECT COUNT(*) AS n FROM v_postings WHERE transaction_id = {got}")
        ),
        0
    );
    let names: Vec<String> = r.events.iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, ["transaction.changed", "transaction.changed"]);

    // Re-importing the card's CSV doesn't bring the duplicate back.
    let again = import(
        &mut b,
        visa,
        json!([row("2026-12-02", 50_000, "PAYMENT THANK YOU")]),
    );
    assert_eq!(again.result["skipped"], 1);
    assert_eq!(
        n(
            &b,
            &format!("SELECT COUNT(*) AS n FROM v_import_rows WHERE transaction_id = {paid}")
        ),
        2,
        "both bank rows now stand for the transfer"
    );

    // Undo restores both entries and their bank rows.
    b.undo(&Ctx::user(), UndoTarget::Change(r.change_id.unwrap()))
        .unwrap();
    assert_eq!(postings(&b, got).len(), 2);
    assert_eq!(postings(&b, paid).len(), 2);
    assert_eq!(
        n(
            &b,
            &format!(
                "SELECT COUNT(*) AS n FROM v_import_rows WHERE transaction_id IN ({paid}, {got})"
            )
        ),
        2
    );
    let unc = n(
        &b,
        "SELECT id AS n FROM v_accounts WHERE system_key = 'uncategorized'",
    );
    assert!(postings(&b, paid).iter().any(|p| p.0 == unc));
}

#[test]
fn an_entry_already_categorized_as_the_transfer_absorbs_its_copy() {
    let (mut b, chq, _) = setup();
    let savings = account(&mut b, "Savings", "asset", None);
    let out = created(&import(
        &mut b,
        chq,
        json!([row("2026-12-01", -30_000, "TO SAVINGS")]),
    ));
    apply(
        &mut b,
        json!({"action": "transaction.set_category", "id": out, "category_id": savings}),
    );
    let copy = created(&import(
        &mut b,
        savings,
        json!([row("2026-12-01", 30_000, "FROM CHEQUING")]),
    ));
    let r = apply(
        &mut b,
        json!({"action": "transaction.match_transfer", "id": out, "other_id": copy}),
    );
    assert_eq!(r.result["merged"], false);
    assert_eq!(
        n(
            &b,
            &format!("SELECT balance_cents AS n FROM v_balances WHERE account_id = {savings}")
        ),
        30_000,
        "counted once"
    );
}

#[test]
fn a_transfer_between_currencies_takes_its_rate_from_what_arrived() {
    let (mut b, chq, _) = setup();
    apply(
        &mut b,
        json!({"action": "book.set_currency", "currency": "CAD"}),
    );
    let usd = account(&mut b, "USD savings", "asset", Some("USD"));
    apply(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "USD", "rate": 1.35}),
    );
    let sent = created(&import(
        &mut b,
        chq,
        json!([row("2026-12-01", -140_000, "TO USD")]),
    ));
    let got = created(&import(
        &mut b,
        usd,
        json!([row("2026-12-01", 100_000, "FROM CAD")]),
    ));
    apply(
        &mut b,
        json!({"action": "transaction.match_transfer", "id": got, "other_id": sent}),
    );
    assert_eq!(
        postings(&b, got),
        [(usd, 100_000, 140_000), (chq, -140_000, -140_000)]
    );
}

#[test]
fn match_transfer_refuses_entries_that_dont_pair() {
    let (mut b, chq, food) = setup();
    let visa = account(&mut b, "Visa", "liability", None);
    let a = created(&import(
        &mut b,
        chq,
        json!([row("2026-12-01", -50_000, "A")]),
    ));
    let same_way = created(&import(
        &mut b,
        visa,
        json!([row("2026-12-01", -50_000, "B")]),
    ));
    let other_amount = created(&import(
        &mut b,
        visa,
        json!([row("2026-12-01", 40_000, "C")]),
    ));
    let same_account = created(&import(
        &mut b,
        chq,
        json!([row("2026-12-01", 50_000, "D")]),
    ));
    let groceries = created(&import(
        &mut b,
        visa,
        json!([row("2026-12-01", 50_000, "E")]),
    ));
    apply(
        &mut b,
        json!({"action": "transaction.set_category", "id": groceries, "category_id": food}),
    );
    let err = |b: &mut Book, other: i64| {
        try_apply(
            b,
            json!({"action": "transaction.match_transfer", "id": a, "other_id": other}),
        )
        .unwrap_err()
    };
    assert!(err(&mut b, same_way).contains("same way"));
    assert!(err(&mut b, other_amount).contains("amounts differ"));
    assert!(err(&mut b, same_account).contains("same account"));
    assert!(err(&mut b, groceries).contains("already has a category"));
    assert!(err(&mut b, a).contains("same transaction"));
}
