//! Accounts in other currencies than the book's.

use nestegg_core::{Action, Book, Ctx, Error, UndoTarget};
use serde_json::{Value, json};

fn try_act(book: &mut Book, v: Value) -> Result<Value, Error> {
    let action: Action = serde_json::from_value(v).expect("valid action json");
    book.apply(&Ctx::user(), action).map(|a| a.result)
}
fn act(book: &mut Book, v: Value) -> Value {
    try_act(book, v).expect("action applies")
}
fn account(book: &mut Book, name: &str, kind: &str, currency: Option<&str>) -> i64 {
    act(
        book,
        json!({"action": "account.create", "name": name, "kind": kind, "currency": currency}),
    )["id"]
        .as_i64()
        .unwrap()
}
fn row(book: &Book, sql: &str) -> serde_json::Map<String, Value> {
    book.query(sql).unwrap().rows.remove(0)
}
fn values(book: &Book, txn: i64) -> Vec<(i64, i64)> {
    book.query(&format!("SELECT amount_cents, value_cents FROM v_postings WHERE transaction_id = {txn} ORDER BY posting_id"))
        .unwrap()
        .rows
        .iter()
        .map(|r| (r["amount_cents"].as_i64().unwrap(), r["value_cents"].as_i64().unwrap()))
        .collect()
}

/// A CAD book with a USD savings account.
fn setup() -> (Book, i64, i64, i64, i64) {
    let mut b = Book::open_in_memory().unwrap();
    act(
        &mut b,
        json!({"action": "book.set_currency", "currency": "cad"}),
    );
    let chq = account(&mut b, "Chequing", "asset", None);
    let usd = account(&mut b, "US Savings", "asset", Some("USD"));
    let food = account(&mut b, "Groceries", "expense", None);
    let interest = account(&mut b, "US Interest", "income", Some("USD"));
    (b, chq, usd, food, interest)
}

#[test]
fn a_transfer_between_currencies_balances_on_value_and_sets_the_rate() {
    let (mut b, chq, usd, _, _) = setup();
    assert_eq!(b.currency().unwrap(), "CAD");
    assert_eq!(
        row(
            &b,
            &format!("SELECT currency FROM v_accounts WHERE id = {chq}")
        )["currency"],
        "CAD"
    );
    // 1400.00 CAD out of chequing arrived as 1000.00 USD.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "payee": "Transfer",
        "account_id": chq, "amount_cents": -140000, "category_id": usd, "category_amount_cents": 100000}),
    );
    let id = t["id"].as_i64().unwrap();
    assert_eq!(values(&b, id), [(-140000, -140000), (100000, 140000)]);
    let rate = row(
        &b,
        "SELECT rate, source FROM v_rates WHERE currency = 'USD'",
    );
    assert_eq!(rate["rate"], 1.4);
    assert_eq!(rate["source"], "transaction");
    let bal = row(
        &b,
        &format!(
            "SELECT balance_cents, currency, book_cents FROM v_balances WHERE account_id = {usd}"
        ),
    );
    assert_eq!(
        (
            bal["balance_cents"].as_i64(),
            bal["currency"].as_str(),
            bal["book_cents"].as_i64()
        ),
        (Some(100000), Some("USD"), Some(140000))
    );

    // A later rate revalues the balance in book currency, not the ledger.
    act(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-20", "currency": "USD", "rate": 1.35}),
    );
    assert_eq!(
        row(
            &b,
            &format!("SELECT book_cents FROM v_balances WHERE account_id = {usd}")
        )["book_cents"],
        135000
    );
    assert_eq!(values(&b, id), [(-140000, -140000), (100000, 140000)]);
}

#[test]
fn missing_values_come_from_rates_and_spending_stays_in_book_currency() {
    let (mut b, _, usd, food, interest) = setup();
    // No rate known yet: say how to give one.
    let err = try_act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-03", "payee": "Whole Foods",
        "account_id": usd, "amount_cents": -5000, "category_id": food}),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("no exchange rate for USD") && err.contains("price.set"),
        "{err}"
    );

    act(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "USD", "rate": 1.3999}),
    );
    // A USD purchase in a CAD category: the category gets the CAD worth.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-03", "payee": "Whole Foods",
        "account_id": usd, "amount_cents": -5000, "category_id": food}),
    );
    assert_eq!(
        values(&b, t["id"].as_i64().unwrap()),
        [(-5000, -7000), (7000, 7000)]
    );

    // All-USD: interest into a USD income account. Both values from the rate.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-30", "payee": "Interest",
        "account_id": usd, "amount_cents": 333, "category_id": interest}),
    );
    assert_eq!(
        values(&b, t["id"].as_i64().unwrap()),
        [(333, 466), (-333, -466)]
    );

    // Three USD postings whose rounded values would be a cent off still balance.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-30", "payee": "Split", "postings": [
        {"account_id": usd, "amount_cents": -3},
        {"account_id": interest, "amount_cents": 1},
        {"account_id": interest, "amount_cents": 2}]}),
    );
    let v = values(&b, t["id"].as_i64().unwrap());
    assert_eq!(v.iter().map(|(_, v)| v).sum::<i64>(), 0, "{v:?}");

    // Moving a USD purchase to a USD category converts back at the rate.
    let cat = account(&mut b, "US Shopping", "expense", Some("USD"));
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-04", "payee": "Target",
        "account_id": usd, "amount_cents": -10000, "category_id": food}),
    );
    let id = t["id"].as_i64().unwrap();
    act(
        &mut b,
        json!({"action": "transaction.set_category", "id": id, "category_id": cat}),
    );
    assert_eq!(values(&b, id), [(-10000, -13999), (10000, 13999)]);
    act(
        &mut b,
        json!({"action": "transaction.set_category", "id": id, "category_id": food}),
    );
    assert_eq!(values(&b, id), [(-10000, -13999), (13999, 13999)]);
}

#[test]
fn bad_values_currencies_and_book_changes_are_refused() {
    let (mut b, chq, usd, food, _) = setup();
    let bad = |b: &mut Book, v: Value| try_act(b, v).unwrap_err().to_string();
    // Values in the book's currency must equal the amount.
    let e = bad(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "postings": [
        {"account_id": chq, "amount_cents": -100, "value_cents": -90}, {"account_id": food, "amount_cents": 100}]}),
    );
    assert!(e.contains("leave value_cents out"), "{e}");
    // A value can't go the other way from its amount.
    let e = bad(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "postings": [
        {"account_id": usd, "amount_cents": 100, "value_cents": -140}, {"account_id": chq, "amount_cents": 140}]}),
    );
    assert!(e.contains("can't be worth"), "{e}");
    // Given values must balance.
    let e = bad(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "postings": [
        {"account_id": usd, "amount_cents": 100, "value_cents": 140}, {"account_id": chq, "amount_cents": -130}]}),
    );
    assert!(
        e.contains("sum to zero in the book's currency (CAD)"),
        "{e}"
    );
    let e = bad(
        &mut b,
        json!({"action": "account.create", "name": "X", "kind": "asset", "currency": "dollars"}),
    );
    assert!(e.contains("3-letter code"), "{e}");
    let e = bad(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "CAD", "rate": 1.0}),
    );
    assert!(e.contains("book's currency"), "{e}");

    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "account_id": chq, "amount_cents": -100, "category_id": food}),
    );
    let e = bad(
        &mut b,
        json!({"action": "book.set_currency", "currency": "EUR"}),
    );
    assert!(e.contains("no transactions"), "{e}");
}

#[test]
fn currency_changes_and_rates_undo() {
    let mut b = Book::open_in_memory().unwrap();
    let ctx = Ctx {
        group_id: Some("g".into()),
        ..Ctx::user()
    };
    let apply = |b: &mut Book, v: Value| b.apply(&ctx, serde_json::from_value(v).unwrap()).unwrap();
    apply(
        &mut b,
        json!({"action": "book.set_currency", "currency": "EUR"}),
    );
    apply(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "USD", "rate": 0.9}),
    );
    apply(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "USD", "rate": 0.95}),
    );
    assert_eq!(
        row(
            &b,
            "SELECT currency FROM v_accounts WHERE system_key = 'uncategorized'"
        )["currency"],
        "EUR"
    );
    assert_eq!(row(&b, "SELECT rate FROM v_rates")["rate"], 0.95);
    b.undo(&Ctx::user(), UndoTarget::Group("g".into())).unwrap();
    assert_eq!(b.currency().unwrap(), "USD");
    assert_eq!(
        row(
            &b,
            "SELECT currency FROM v_accounts WHERE system_key = 'uncategorized'"
        )["currency"],
        "USD"
    );
    assert_eq!(row(&b, "SELECT COUNT(*) AS n FROM v_rates")["n"], 0);
}

#[test]
fn a_bank_file_for_a_usd_account_imports_at_the_days_rate() {
    let (mut b, _, usd, _, _) = setup();
    act(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "USD", "rate": 1.4}),
    );
    let r = act(
        &mut b,
        json!({"action": "import.rows", "account_id": usd, "file_name": "us.csv", "parser": "manual",
        "rows": [{"date": "2026-11-02", "amount_cents": -2500, "payee": "AMAZON.COM"}]}),
    );
    let id = r["created"][0].as_i64().unwrap();
    assert_eq!(
        values(&b, id),
        [(-2500, -3500), (3500, 3500)],
        "Uncategorized gets the CAD worth"
    );
}

#[test]
fn a_new_book_needs_a_currency_until_one_is_chosen() {
    let mut b = Book::open_in_memory().unwrap();
    assert!(b.needs_currency().unwrap());
    act(
        &mut b,
        json!({"action": "book.set_currency", "currency": "USD"}),
    );
    assert!(!b.needs_currency().unwrap(), "keeping USD is a choice too");
    b.undo(&Ctx::user(), UndoTarget::Last).unwrap();
    assert!(
        !b.needs_currency().unwrap(),
        "undo doesn't bring the prompt back"
    );
}

#[test]
fn a_book_with_transactions_doesnt_ask() {
    let mut b = Book::open_in_memory().unwrap();
    let chq = account(&mut b, "Chequing", "asset", None);
    let food = account(&mut b, "Groceries", "expense", None);
    act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-01-02", "payee": "Shop",
        "postings": [{"account_id": chq, "amount_cents": -500}, {"account_id": food, "amount_cents": 500}]}),
    );
    assert!(!b.needs_currency().unwrap());
}

#[test]
fn currencies_without_cents_count_in_their_smallest_unit() {
    let (mut b, chq, _, food, _) = setup();
    let yen = account(&mut b, "Japan trip", "asset", Some("JPY"));
    let dinar = account(&mut b, "Kuwait", "asset", Some("KWD"));
    let decimals = |b: &Book, id: i64| {
        row(
            b,
            &format!("SELECT decimals FROM v_accounts WHERE id = {id}"),
        )["decimals"]
            .clone()
    };
    assert_eq!(decimals(&b, chq), 2);
    assert_eq!(decimals(&b, yen), 0);
    assert_eq!(decimals(&b, dinar), 3);
    assert_eq!(row(&b, "SELECT decimals, unit FROM v_book")["unit"], 100);

    // 1000.00 CAD bought 109,890 yen: amounts are yen, not hundredths of one.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-01", "payee": "Exchange",
        "account_id": chq, "amount_cents": -100000, "category_id": yen, "category_amount_cents": 109890}),
    );
    assert_eq!(
        values(&b, t["id"].as_i64().unwrap()),
        [(-100000, -100000), (109890, 100000)]
    );
    // Rates are per whole unit: 1 JPY = 0.0091 CAD.
    let rate = row(&b, "SELECT rate FROM v_rates WHERE currency = 'JPY'")["rate"]
        .as_f64()
        .unwrap();
    assert!((rate - 0.0091).abs() < 1e-6, "{rate}");
    // Ramen for 1,500 yen is 13.65 CAD of groceries.
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-03", "payee": "Ramen",
        "account_id": yen, "amount_cents": -1500, "category_id": food}),
    );
    assert_eq!(
        values(&b, t["id"].as_i64().unwrap()),
        [(-1500, -1365), (1365, 1365)]
    );
    assert_eq!(
        row(
            &b,
            &format!("SELECT balance_cents, book_cents FROM v_balances WHERE account_id = {yen}")
        )["book_cents"],
        98635
    );

    // 1 KWD = 4.5 CAD; 2.500 KWD (2500 fils) is 11.25 CAD.
    act(
        &mut b,
        json!({"action": "price.set", "date": "2026-11-01", "currency": "KWD", "rate": 4.5}),
    );
    let t = act(
        &mut b,
        json!({"action": "transaction.create", "date": "2026-11-03", "payee": "Lunch",
        "account_id": dinar, "amount_cents": -2500, "category_id": food}),
    );
    assert_eq!(
        values(&b, t["id"].as_i64().unwrap()),
        [(-2500, -1125), (1125, 1125)]
    );
}

#[test]
fn a_book_from_before_currencies_had_decimals_is_rescaled_once() {
    let dir = std::env::temp_dir().join(format!("nestegg-decimals-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.sqlite");
    let (yen, usd) = {
        let mut b = Book::open(&path).unwrap();
        act(
            &mut b,
            json!({"action": "book.set_currency", "currency": "CAD"}),
        );
        let chq = account(&mut b, "Chequing", "asset", None);
        let yen = account(&mut b, "Yen", "asset", Some("JPY"));
        let usd = account(&mut b, "US", "asset", Some("USD"));
        for (to, cad, got) in [(yen, -100000, 109890), (usd, -14000, 10000)] {
            act(
                &mut b,
                json!({"action": "transaction.create", "date": "2026-11-01", "payee": "Exchange",
                "account_id": chq, "amount_cents": cad, "category_id": to, "category_amount_cents": got}),
            );
        }
        (yen, usd)
    };
    // Store it the way schema V6 did: yen in hundredths.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "UPDATE postings SET amount_cents = amount_cents * 100 WHERE account_id = {yen};
         DROP VIEW v_balances; DROP VIEW v_rates; DROP VIEW v_accounts; DROP VIEW v_book;
         DROP VIEW v_currencies; DROP TABLE currencies;
         CREATE VIEW v_book AS SELECT 'CAD' AS currency;
         CREATE VIEW v_accounts AS SELECT 1 AS id;
         CREATE VIEW v_rates AS SELECT 1 AS rate;
         CREATE VIEW v_balances AS SELECT 1 AS account_id;
         PRAGMA user_version = 6;"
    ))
    .unwrap();
    drop(conn);

    for _ in 0..2 {
        let b = Book::open(&path).unwrap();
        let bal = |id: i64| {
            row(
                &b,
                &format!(
                    "SELECT balance_cents, book_cents FROM v_balances WHERE account_id = {id}"
                ),
            )
        };
        assert_eq!(bal(yen)["balance_cents"], 109890);
        assert_eq!(bal(yen)["book_cents"], 100000);
        assert_eq!(bal(usd)["balance_cents"], 10000);
        assert_eq!(bal(usd)["book_cents"], 14000);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
