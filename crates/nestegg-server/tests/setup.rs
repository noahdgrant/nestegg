//! First run: when the welcome is offered, creating starting accounts, and a
//! GnuCash import from the browser.

use nestegg_core::Book;
use nestegg_plugins::Host;
use nestegg_server::setup::{NewAccount, create_accounts, import_gnucash, needs_setup};

fn host(name: &str) -> Host {
    let dir = std::env::temp_dir().join(format!("nestegg-setup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Host::load(Book::open_in_memory().unwrap(), &dir, &Default::default()).unwrap()
}

fn account(name: &str, kind: &str, currency: Option<&str>) -> NewAccount {
    NewAccount {
        name: name.into(),
        kind: kind.into(),
        currency: currency.map(Into::into),
    }
}

fn names(h: &Host) -> Vec<String> {
    h.book()
        .query("SELECT name FROM v_accounts WHERE system_key IS NULL ORDER BY id")
        .unwrap()
        .rows
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn starting_accounts_are_made_together_and_undo_together() {
    let mut h = host("accounts");
    assert!(needs_setup(&h.book()));

    // One bad account: none are made.
    let err = create_accounts(
        &mut h,
        vec![
            account("Chequing", "asset", None),
            account("Oops", "nonsense", None),
        ],
    )
    .unwrap_err();
    assert!(err.starts_with("Oops:"), "{err}");
    assert!(names(&h).is_empty());
    assert!(needs_setup(&h.book()));

    let out = create_accounts(
        &mut h,
        vec![
            account("Chequing", "asset", None),
            account("US savings", "asset", Some("USD")),
            account("Visa", "liability", None),
            account("Groceries", "expense", None),
            account("Salary", "income", None),
        ],
    )
    .unwrap();
    assert_eq!(out["ids"].as_array().unwrap().len(), 5);
    assert_eq!(
        names(&h),
        ["Chequing", "US savings", "Visa", "Groceries", "Salary"]
    );
    assert_eq!(
        h.book()
            .query("SELECT currency FROM v_accounts WHERE name = 'US savings'")
            .unwrap()
            .rows[0]["currency"],
        "USD"
    );
    assert!(!needs_setup(&h.book()));

    h.book()
        .undo(&nestegg_core::Ctx::user(), nestegg_core::UndoTarget::Last)
        .unwrap();
    assert!(names(&h).is_empty(), "one undo removes them all");
    assert!(create_accounts(&mut h, vec![]).is_err());
}

const GNUCASH: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<gnc-v2 xmlns:gnc="http://www.gnucash.org/XML/gnc" xmlns:act="http://www.gnucash.org/XML/act"
 xmlns:book="http://www.gnucash.org/XML/book" xmlns:cmdty="http://www.gnucash.org/XML/cmdty"
 xmlns:slot="http://www.gnucash.org/XML/slot" xmlns:split="http://www.gnucash.org/XML/split"
 xmlns:trn="http://www.gnucash.org/XML/trn" xmlns:ts="http://www.gnucash.org/XML/ts">
<gnc:book version="2.0.0"><book:id type="guid">b</book:id>
<gnc:account version="2.0.0"><act:name>Root Account</act:name><act:id type="guid">root</act:id><act:type>ROOT</act:type>
<act:commodity><cmdty:space>CURRENCY</cmdty:space><cmdty:id>EUR</cmdty:id></act:commodity></gnc:account>
<gnc:account version="2.0.0"><act:name>Bank</act:name><act:id type="guid">bank</act:id><act:type>BANK</act:type>
<act:commodity><cmdty:space>CURRENCY</cmdty:space><cmdty:id>EUR</cmdty:id></act:commodity><act:parent type="guid">root</act:parent></gnc:account>
<gnc:account version="2.0.0"><act:name>Salary</act:name><act:id type="guid">sal</act:id><act:type>INCOME</act:type>
<act:commodity><cmdty:space>CURRENCY</cmdty:space><cmdty:id>EUR</cmdty:id></act:commodity><act:parent type="guid">root</act:parent></gnc:account>
<gnc:transaction version="2.0.0"><trn:id type="guid">t</trn:id>
<trn:currency><cmdty:space>CURRENCY</cmdty:space><cmdty:id>EUR</cmdty:id></trn:currency>
<trn:date-posted><ts:date>2026-11-15 10:59:00 +0000</ts:date></trn:date-posted>
<trn:description>Pay</trn:description>
<trn:splits>
<trn:split><split:id type="guid">s1</split:id><split:reconciled-state>c</split:reconciled-state><split:value>250000/100</split:value><split:quantity>250000/100</split:quantity><split:account type="guid">bank</split:account></trn:split>
<trn:split><split:id type="guid">s2</split:id><split:reconciled-state>n</split:reconciled-state><split:value>-250000/100</split:value><split:quantity>-250000/100</split:quantity><split:account type="guid">sal</split:account></trn:split>
</trn:splits></gnc:transaction>
</gnc:book></gnc-v2>"#;

#[test]
fn a_gnucash_book_is_previewed_then_imported() {
    let mut h = host("gnucash");
    let preview = import_gnucash(&mut h, GNUCASH.as_bytes(), true).unwrap();
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["transactions_created"], 1);
    assert_eq!(preview["currency"], "EUR");
    assert_eq!(preview["balances_match"], true);
    assert!(names(&h).is_empty(), "a preview changes nothing");
    assert!(needs_setup(&h.book()));

    let done = import_gnucash(&mut h, GNUCASH.as_bytes(), false).unwrap();
    assert_eq!(done["transactions_created"], 1);
    assert_eq!(h.book().currency().unwrap(), "EUR");
    assert!(!needs_setup(&h.book()));

    let err = import_gnucash(&mut h, b"not a gnucash file", true).unwrap_err();
    assert!(!err.is_empty());
}
