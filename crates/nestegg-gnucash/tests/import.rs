use std::io::Write;

use nestegg_core::{Book, Ctx, UndoTarget};
use nestegg_gnucash::{import, read_file};

fn account(
    id: &str,
    name: &str,
    kind: &str,
    parent: Option<&str>,
    cmdty: &str,
    slots: &str,
) -> String {
    let parent = parent
        .map(|p| format!(r#"<act:parent type="guid">{p}</act:parent>"#))
        .unwrap_or_default();
    format!(
        r#"<gnc:account version="2.0.0"><act:name>{name}</act:name><act:id type="guid">{id}</act:id>
<act:type>{kind}</act:type><act:commodity><cmdty:space>CURRENCY</cmdty:space><cmdty:id>{cmdty}</cmdty:id></act:commodity>
{parent}<act:slots>{slots}</act:slots></gnc:account>"#
    )
}

fn slot(key: &str, value: &str) -> String {
    format!(
        r#"<slot><slot:key>{key}</slot:key><slot:value type="string">{value}</slot:value></slot>"#
    )
}

fn txn(
    date: &str,
    desc: &str,
    currency: &str,
    extra: &str,
    splits: &[(&str, &str, char)],
) -> String {
    let splits: String = splits
        .iter()
        .map(|(acct, value, rec)| {
            // "value|quantity" when they differ (an account in another currency).
            let (value, quantity) = value.split_once('|').unwrap_or((value, value));
            format!(
                r#"<trn:split><split:id type="guid">x</split:id><split:reconciled-state>{rec}</split:reconciled-state>
<split:value>{value}</split:value><split:quantity>{quantity}</split:quantity><split:account type="guid">{acct}</split:account></trn:split>"#
            )
        })
        .collect();
    format!(
        r#"<gnc:transaction version="2.0.0"><trn:id type="guid">t</trn:id>
<trn:currency><cmdty:space>CURRENCY</cmdty:space><cmdty:id>{currency}</cmdty:id></trn:currency>
<trn:date-posted><ts:date>{date} 10:59:00 +0000</ts:date></trn:date-posted>
<trn:description>{desc}</trn:description>{extra}
<trn:splits>{splits}</trn:splits></gnc:transaction>"#
    )
}

fn book_xml(extra_txns: &str) -> String {
    let accounts = [
        account("root", "Root Account", "ROOT", None, "CAD", ""),
        account(
            "assets",
            "Assets",
            "ASSET",
            Some("root"),
            "CAD",
            &slot("placeholder", "true"),
        ),
        account("chq", "Chequing", "BANK", Some("assets"), "CAD", ""),
        account(
            "old",
            "Old Savings",
            "BANK",
            Some("assets"),
            "CAD",
            &slot("hidden", "true"),
        ),
        account("usd", "US Savings", "BANK", Some("assets"), "USD", ""),
        account("visa", "Visa", "CREDIT", Some("root"), "CAD", ""),
        account("exp", "Expenses", "EXPENSE", Some("root"), "CAD", ""),
        account("food", "Food", "EXPENSE", Some("exp"), "CAD", ""),
        account("groc", "Groceries", "EXPENSE", Some("food"), "CAD", ""),
        account("int-e", "Interest", "EXPENSE", Some("exp"), "CAD", ""),
        account("inc", "Income", "INCOME", Some("root"), "CAD", ""),
        account("sal", "Salary", "INCOME", Some("inc"), "CAD", ""),
        account("int-i", "Interest", "INCOME", Some("inc"), "CAD", ""),
        account("eq", "Opening Balances", "EQUITY", Some("root"), "CAD", ""),
        account("imb", "Imbalance-CAD", "BANK", Some("root"), "CAD", ""),
    ]
    .concat();
    let notes = r#"<trn:num>42</trn:num><trn:slots><slot><slot:key>notes</slot:key><slot:value type="string">split with Sam</slot:value></slot>
<slot><slot:key>date-posted</slot:key><slot:value type="gdate"><gdate>2026-11-03</gdate></slot:value></slot></trn:slots>"#;
    let txns = [
        txn(
            "2026-10-01",
            "Opening",
            "CAD",
            "",
            &[
                ("chq", "100000/100", 'y'),
                ("old", "5000/100", 'n'),
                ("eq", "-105000/100", 'n'),
            ],
        ),
        txn(
            "2026-10-02",
            "Old savings closed",
            "CAD",
            "",
            &[("chq", "5000/100", 'c'), ("old", "-5000/100", 'c')],
        ),
        txn(
            "2026-10-15",
            "PAYROLL",
            "CAD",
            "",
            &[("chq", "250000/100", 'c'), ("sal", "-250000/100", 'n')],
        ),
        // A grocery run paid half by Visa, half from chequing (3 splits).
        txn(
            "2026-11-02 23:00:00",
            "NO FRILLS",
            "CAD",
            notes,
            &[
                ("groc", "8743/100", 'n'),
                ("visa", "-4000/100", 'n'),
                ("chq", "-4743/100", 'n'),
            ],
        ),
        txn(
            "2026-11-05",
            "MYSTERY",
            "CAD",
            "",
            &[("imb", "1250/100", 'n'), ("chq", "-1250/100", 'n')],
        ),
        txn(
            "2026-11-06",
            "Bank interest",
            "CAD",
            "",
            &[("chq", "3/100", 'n'), ("int-i", "-3/100", 'n')],
        ),
    ]
    .concat();
    format!(
        r#"<?xml version="1.0" encoding="utf-8" ?>
<gnc-v2 xmlns:gnc="http://www.gnucash.org/XML/gnc" xmlns:act="http://www.gnucash.org/XML/act"
 xmlns:book="http://www.gnucash.org/XML/book" xmlns:cmdty="http://www.gnucash.org/XML/cmdty"
 xmlns:slot="http://www.gnucash.org/XML/slot" xmlns:split="http://www.gnucash.org/XML/split"
 xmlns:trn="http://www.gnucash.org/XML/trn" xmlns:ts="http://www.gnucash.org/XML/ts" xmlns:bgt="http://www.gnucash.org/XML/bgt" xmlns:price="http://www.gnucash.org/XML/price">
<gnc:book version="2.0.0"><book:id type="guid">b</book:id>
{accounts}{txns}{extra_txns}
<gnc:pricedb version="1">
<price><price:commodity><cmdty:space>CURRENCY</cmdty:space><cmdty:id>USD</cmdty:id></price:commodity>
<price:currency><cmdty:space>CURRENCY</cmdty:space><cmdty:id>CAD</cmdty:id></price:currency>
<price:time><ts:date>2026-11-01 10:59:00 +0000</ts:date></price:time><price:value>139/100</price:value></price>
<price><price:commodity><cmdty:space>NASDAQ</cmdty:space><cmdty:id>AAPL</cmdty:id></price:commodity>
<price:currency><cmdty:space>CURRENCY</cmdty:space><cmdty:id>USD</cmdty:id></price:currency>
<price:time><ts:date>2026-11-01 10:59:00 +0000</ts:date></price:time><price:value>230/1</price:value></price>
</gnc:pricedb>
<gnc:budget version="2.0.0"><bgt:id type="guid">g</bgt:id><bgt:name>Empty</bgt:name></gnc:budget>
</gnc:book></gnc-v2>"#
    )
}

fn gz(text: &str) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

fn ctx() -> Ctx {
    Ctx {
        group_id: Some("gc".into()),
        ..Ctx::new("user")
    }
}

fn rows(book: &Book, sql: &str) -> Vec<serde_json::Map<String, serde_json::Value>> {
    book.query(sql).unwrap().rows
}

#[test]
fn imports_accounts_transactions_and_cleared_status_with_matching_balances() {
    let g = read_file(&gz(&book_xml(""))).unwrap();
    let mut book = Book::open_in_memory().unwrap();
    let r = import(&mut book, &g, &ctx(), false).unwrap();
    assert!(r.balances_match);
    assert_eq!(r.currency, "CAD");
    assert_eq!(r.transactions_created, 6);
    assert_eq!(r.accounts_created, 13, "15 minus Root and Imbalance");
    assert_eq!(r.foreign_accounts.get("USD"), Some(&1));
    assert_eq!(r.rates_imported, 1);
    assert_eq!(r.accounts_archived, ["Assets:Old Savings"]);
    assert_eq!(r.uncategorized_transactions, 1);
    assert_eq!(r.cleared_postings, 4);
    assert_eq!(r.first_date.as_deref(), Some("2026-10-01"));
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert!(
        r.notes.iter().any(|n| n.contains("empty GnuCash budget")),
        "{:?}",
        r.notes
    );
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("1 stock and fund prices")),
        "{:?}",
        r.notes
    );

    let bal = |path: &str| -> i64 {
        rows(&book, &format!(
            "SELECT b.balance_cents FROM v_balances b JOIN v_accounts a ON a.id = b.account_id WHERE a.path = '{path}'"
        ))[0]["balance_cents"].as_i64().unwrap()
    };
    assert_eq!(
        bal("Assets:Chequing"),
        100000 + 5000 + 250000 - 4743 - 1250 + 3
    );
    assert_eq!(bal("Visa"), -4000);
    assert_eq!(bal("Expenses:Food:Groceries"), 8743);
    assert_eq!(
        bal("Uncategorized"),
        1250,
        "GnuCash's Imbalance account became Uncategorized"
    );
    assert_eq!(bal("Income:Interest"), -3);
    assert_eq!(bal("Expenses:Interest"), 0);

    // The posted-date slot wins over the timestamp; number and notes go in the memo.
    let t = &rows(
        &book,
        "SELECT date, payee, memo FROM v_transactions WHERE payee = 'NO FRILLS' LIMIT 1",
    )[0];
    assert_eq!(t["date"], "2026-11-03");
    assert_eq!(t["memo"], "No. 42: split with Sam");
    let kinds = rows(&book, "SELECT kind FROM v_accounts WHERE path = 'Visa'");
    assert_eq!(kinds[0]["kind"], "liability");
    assert_eq!(
        rows(
            &book,
            "SELECT archived FROM v_accounts WHERE name = 'Old Savings'"
        )[0]["archived"],
        1
    );

    // The import is one group: one undo removes all of it.
    book.undo(&Ctx::user(), UndoTarget::Group("gc".into()))
        .unwrap();
    assert_eq!(
        rows(&book, "SELECT COUNT(*) AS n FROM v_accounts")[0]["n"],
        1
    );
    assert_eq!(
        rows(&book, "SELECT COUNT(*) AS n FROM v_postings")[0]["n"],
        0
    );
}

#[test]
fn dry_run_saves_nothing_and_a_used_account_or_book_we_cant_represent_stops_it() {
    let g = read_file(book_xml("").as_bytes()).unwrap(); // uncompressed works too
    let mut book = Book::open_in_memory().unwrap();
    let r = import(&mut book, &g, &ctx(), true).unwrap();
    assert!(r.dry_run && r.balances_match);
    assert_eq!(
        rows(&book, "SELECT COUNT(*) AS n FROM v_accounts")[0]["n"],
        1
    );

    // A stock account in use can't come across.
    let stock = format!(
        r#"<gnc:account version="2.0.0"><act:name>AAPL</act:name><act:id type="guid">aapl</act:id><act:type>STOCK</act:type>
<act:commodity><cmdty:space>NASDAQ</cmdty:space><cmdty:id>AAPL</cmdty:id></act:commodity><act:parent type="guid">assets</act:parent></gnc:account>{}"#,
        txn(
            "2026-11-07",
            "Buy",
            "CAD",
            "",
            &[("aapl", "30000/100|1/1", 'n'), ("chq", "-30000/100", 'n')]
        )
    );
    let err = import(
        &mut book,
        &read_file(book_xml(&stock).as_bytes()).unwrap(),
        &ctx(),
        false,
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("Assets:AAPL: STOCK accounts aren't supported"),
        "{err}"
    );
    assert_eq!(
        rows(&book, "SELECT COUNT(*) AS n FROM v_accounts")[0]["n"],
        1,
        "nothing saved"
    );

    // Fractions of a cent can't either.
    let odd = txn(
        "2026-11-08",
        "Odd",
        "CAD",
        "",
        &[("chq", "1/1000", 'n'), ("sal", "-1/1000", 'n')],
    );
    let err = import(
        &mut book,
        &read_file(book_xml(&odd).as_bytes()).unwrap(),
        &ctx(),
        false,
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("not a whole number of the currency's smallest unit"),
        "{err}"
    );

    // Only into a new book.
    let g = read_file(book_xml("").as_bytes()).unwrap();
    import(&mut book, &g, &ctx(), false).unwrap();
    let err = import(&mut book, &g, &ctx(), false)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("already has accounts or transactions"),
        "{err}"
    );
}

#[test]
fn other_formats_are_explained() {
    let err = read_file(b"SQLite format 3\0rest").unwrap_err().to_string();
    assert!(err.contains("File > Save As"), "{err}");
    let err = read_file(b"<html></html>").unwrap_err().to_string();
    assert!(err.contains("not a GnuCash XML book"), "{err}");
}

#[test]
fn accounts_in_other_currencies_keep_their_amounts_and_values() {
    // 1400.00 CAD moved to US savings as 1000.00 USD (a CAD transaction);
    // 5.00 USD of interest booked in CAD (a USD transaction whose CAD split
    // GnuCash stored as 7.00 CAD); 3.00 USD of interest into a USD income
    // account, valued from the nearest rate.
    let extra = [
        account("usint", "US Interest", "INCOME", Some("inc"), "USD", ""),
        txn(
            "2026-11-07",
            "To US savings",
            "CAD",
            "",
            &[
                ("usd", "140000/100|100000/100", 'n'),
                ("chq", "-140000/100", 'n'),
            ],
        ),
        txn(
            "2026-11-30",
            "US interest",
            "USD",
            "",
            &[("usd", "500/100", 'n'), ("int-i", "-500/100|-700/100", 'n')],
        ),
        txn(
            "2026-12-01",
            "More US interest",
            "USD",
            "",
            &[("usd", "300/100", 'n'), ("usint", "-300/100", 'n')],
        ),
    ]
    .concat();
    let g = read_file(book_xml(&extra).as_bytes()).unwrap();
    let mut book = Book::open_in_memory().unwrap();
    let r = import(&mut book, &g, &ctx(), false).unwrap();
    assert!(r.balances_match);
    let posting = |payee: &str, path: &str| {
        let r = &rows(&book, &format!(
            "SELECT p.amount_cents, p.value_cents, p.currency FROM v_postings p JOIN v_accounts a ON a.id = p.account_id
             WHERE p.payee = '{payee}' AND a.path = '{path}'"
        ))[0];
        (
            r["amount_cents"].as_i64().unwrap(),
            r["value_cents"].as_i64().unwrap(),
            r["currency"].as_str().unwrap().to_string(),
        )
    };
    assert_eq!(
        posting("To US savings", "Assets:US Savings"),
        (100000, 140000, "USD".into())
    );
    assert_eq!(
        posting("To US savings", "Assets:Chequing"),
        (-140000, -140000, "CAD".into())
    );
    assert_eq!(
        posting("US interest", "Assets:US Savings"),
        (500, 700, "USD".into())
    );
    assert_eq!(
        posting("US interest", "Income:Interest"),
        (-700, -700, "CAD".into())
    );
    // The transfer's 1.40 on Nov 7 is nearer than the 1.39 price of Nov 1.
    assert_eq!(
        posting("More US interest", "Assets:US Savings"),
        (300, 420, "USD".into())
    );
    assert_eq!(
        posting("More US interest", "Income:US Interest"),
        (-300, -420, "USD".into())
    );
    let bal = &rows(
        &book,
        "SELECT balance_cents, book_cents FROM v_balances b JOIN v_accounts a ON a.id = b.account_id WHERE a.path = 'Assets:US Savings'",
    )[0];
    assert_eq!(bal["balance_cents"], 100800);
    assert_eq!(bal["book_cents"], 141120, "at the latest rate, 1.40");
}

/// hledger, if there is one: `NESTEGG_HLEDGER` names it (CI sets it, so the
/// test can't skip there by accident), otherwise `hledger` on the PATH.
fn hledger() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("NESTEGG_HLEDGER") {
        return Some(p.into());
    }
    std::process::Command::new("hledger")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| "hledger".into())
}

#[test]
fn a_ledger_export_loads_in_hledger_with_the_same_balances() {
    let extra = [
        account("usint", "US Interest", "INCOME", Some("inc"), "USD", ""),
        account("jpy", "Japan", "BANK", Some("assets"), "JPY", ""),
        // Yen have no smaller unit: 109,890 of them for 1000.00 CAD.
        txn(
            "2026-11-08",
            "To Japan",
            "CAD",
            "",
            &[
                ("jpy", "100000/100|109890/1", 'n'),
                ("chq", "-100000/100", 'n'),
            ],
        ),
        txn(
            "2026-11-07",
            "To US savings",
            "CAD",
            "",
            &[
                ("usd", "140000/100|100000/100", 'n'),
                ("chq", "-140000/100", 'n'),
            ],
        ),
        txn(
            "2026-12-01",
            "More US interest",
            "USD",
            "",
            &[("usd", "300/100", 'n'), ("usint", "-300/100", 'n')],
        ),
    ]
    .concat();
    let g = read_file(book_xml(&extra).as_bytes()).unwrap();
    let mut book = Book::open_in_memory().unwrap();
    import(&mut book, &g, &ctx(), false).unwrap();

    let mut journal = Vec::new();
    nestegg_core::export::ledger(&book, &mut journal).unwrap();
    let journal = String::from_utf8(journal).unwrap();
    assert!(journal.contains("P 2026-11-01 USD 1.39 CAD"), "{journal}");
    assert!(
        journal.contains("account Assets:US Savings  ; type: Asset"),
        "{journal}"
    );
    assert!(
        journal.contains("Assets:US Savings  1000.00 USD @@ 1400.00 CAD"),
        "{journal}"
    );

    assert!(journal.contains("commodity 1000. JPY"), "{journal}");
    assert!(
        journal.contains("Assets:Japan  109890 JPY @@ 1000.00 CAD"),
        "{journal}"
    );

    let mut csv = Vec::new();
    nestegg_core::export::csv(&book, &mut csv).unwrap();
    let csv = String::from_utf8(csv).unwrap();
    assert!(
        csv.lines().any(|l| l.starts_with("2026-11-07,")
            && l.contains(",Assets:US Savings,asset,1000.00,USD,1400.00,CAD,")),
        "{csv}"
    );

    let Some(hledger) = hledger() else {
        eprintln!("skipped the hledger check: no hledger found");
        return;
    };
    let path = std::env::temp_dir().join(format!("nestegg-export-{}.journal", std::process::id()));
    std::fs::write(&path, &journal).unwrap();
    let out = std::process::Command::new(&hledger)
        .arg("-f")
        .arg(&path)
        .args([
            "balance",
            "--flat",
            "--empty",
            "--no-total",
            "-O",
            "csv",
            "--layout",
            "bare",
        ])
        .output()
        .expect("running hledger");
    assert!(
        out.status.success(),
        "hledger rejected the journal:\n{}\n{journal}",
        String::from_utf8_lossy(&out.stderr)
    );
    let strict = std::process::Command::new(&hledger)
        .arg("-f")
        .arg(&path)
        .args(["check", "--strict"])
        .output()
        .expect("running hledger");
    assert!(
        strict.status.success(),
        "hledger check --strict:\n{}",
        String::from_utf8_lossy(&strict.stderr)
    );
    // "account","commodity","balance" rows, one per account and commodity.
    let mut theirs = std::collections::BTreeMap::new();
    for line in String::from_utf8(out.stdout).unwrap().lines().skip(1) {
        let cols: Vec<String> = line
            .split(',')
            .map(|c| c.trim_matches('"').to_string())
            .collect();
        let unit = if cols[1] == "JPY" { 1.0 } else { 100.0 };
        let cents = (cols[2].parse::<f64>().unwrap() * unit).round() as i64;
        if cents != 0 {
            theirs.insert((cols[0].clone(), cols[1].clone()), cents);
        }
    }
    let mut ours = std::collections::BTreeMap::new();
    for r in rows(
        &book,
        "SELECT a.path, a.currency, b.balance_cents FROM v_balances b JOIN v_accounts a ON a.id = b.account_id
         WHERE b.balance_cents <> 0",
    ) {
        ours.insert(
            (
                r["path"].as_str().unwrap().to_string(),
                r["currency"].as_str().unwrap().to_string(),
            ),
            r["balance_cents"].as_i64().unwrap(),
        );
    }
    let _ = std::fs::remove_file(&path);
    assert!(!ours.is_empty());
    assert_eq!(theirs, ours);
}
