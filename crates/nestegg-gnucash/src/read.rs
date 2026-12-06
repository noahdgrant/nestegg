//! Reading GnuCash's XML book format into plain structs.

use anyhow::{Context, Result, anyhow, bail};
use roxmltree::{Document, Node};

#[derive(Debug, Clone)]
pub struct GnuCash {
    /// The currency most transactions are in.
    pub currency: String,
    pub accounts: Vec<Account>,
    pub transactions: Vec<Txn>,
    /// Names of budgets that have amounts.
    pub budgets: Vec<String>,
    pub empty_budgets: usize,
    pub scheduled: usize,
    /// Exchange rates between currencies (stock prices are left out).
    pub prices: Vec<Price>,
    /// Prices of stocks and funds, which aren't imported.
    pub other_prices: usize,
    pub business: usize,
}

/// One unit of `commodity` was worth `value` of `currency` on `date`.
#[derive(Debug, Clone)]
pub struct Price {
    pub date: String,
    pub commodity: String,
    pub currency: String,
    pub value: (i64, i64),
}

#[derive(Debug, Clone)]
pub struct Account {
    pub guid: String,
    pub name: String,
    /// GnuCash's type: BANK, EXPENSE, ROOT, ...
    pub kind: String,
    pub parent: Option<String>,
    /// Currency code, or `space:id` for anything else (a stock).
    pub commodity: String,
    pub hidden: bool,
    pub placeholder: bool,
}

#[derive(Debug, Clone)]
pub struct Txn {
    pub date: String,
    pub description: String,
    pub num: Option<String>,
    pub notes: Option<String>,
    pub currency: String,
    pub splits: Vec<Split>,
}

#[derive(Debug, Clone)]
pub struct Split {
    pub account: String,
    pub value: (i64, i64),
    pub quantity: (i64, i64),
    pub memo: Option<String>,
    pub action: Option<String>,
    /// n (new), c (cleared), y (reconciled), f (frozen), v (void)
    pub reconciled: char,
}

const NS: &str = "http://www.gnucash.org/XML/";

fn is(n: &Node, prefix: &str, name: &str) -> bool {
    n.is_element()
        && n.tag_name().name() == name
        && n.tag_name().namespace().and_then(|ns| ns.strip_prefix(NS)) == Some(prefix)
}

fn child<'a, 'i>(n: &Node<'a, 'i>, prefix: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(c, prefix, name))
}

fn children<'a, 'i>(
    n: &Node<'a, 'i>,
    prefix: &'a str,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |c| is(c, prefix, name))
}

fn text(n: &Node, prefix: &str, name: &str) -> Option<String> {
    child(n, prefix, name)
        .and_then(|c| c.text())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

fn commodity(n: &Node, prefix: &str, name: &str) -> String {
    let Some(c) = child(n, prefix, name) else {
        return String::new();
    };
    let space = text(&c, "cmdty", "space").unwrap_or_default();
    let id = text(&c, "cmdty", "id").unwrap_or_default();
    if space == "CURRENCY" || space == "ISO4217" {
        id
    } else {
        format!("{space}:{id}")
    }
}

fn numeric(s: &str) -> Result<(i64, i64)> {
    let (n, d) = s.trim().split_once('/').unwrap_or((s.trim(), "1"));
    Ok((
        n.parse().with_context(|| format!("bad amount {s}"))?,
        d.parse().with_context(|| format!("bad amount {s}"))?,
    ))
}

/// `key -> value node` for a `*:slots` element.
fn slots<'a, 'i>(n: &Node<'a, 'i>, prefix: &str) -> Vec<(String, Node<'a, 'i>)> {
    let Some(s) = child(n, prefix, "slots") else {
        return Vec::new();
    };
    s.children()
        .filter(|c| c.is_element() && c.tag_name().name() == "slot")
        .filter_map(|slot| {
            let key = text(&slot, "slot", "key")?;
            let value = child(&slot, "slot", "value")?;
            Some((key, value))
        })
        .collect()
}

fn slot_text(slots: &[(String, Node)], key: &str) -> Option<String> {
    slots
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| v.text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Any non-zero number anywhere under a budget's amounts.
fn has_amounts(n: &Node) -> bool {
    n.descendants().any(|d| {
        d.attribute("type") == Some("numeric")
            && d.text()
                .and_then(|t| numeric(t).ok())
                .is_some_and(|(n, _)| n != 0)
    })
}

pub fn read(xml: &str) -> Result<GnuCash> {
    let doc = Document::parse(xml).context("the GnuCash file is not valid XML")?;
    let root = doc.root_element();
    if root.tag_name().name() != "gnc-v2" {
        bail!(
            "not a GnuCash XML book (the root element is <{}>)",
            root.tag_name().name()
        );
    }
    let books: Vec<Node> = children(&root, "gnc", "book").collect();
    let book = match books.as_slice() {
        [b] => *b,
        [] => bail!("the file has no book"),
        _ => bail!("the file has {} books; Nestegg imports one", books.len()),
    };

    let mut accounts = Vec::new();
    for a in children(&book, "gnc", "account") {
        let s = slots(&a, "act");
        accounts.push(Account {
            guid: text(&a, "act", "id").ok_or_else(|| anyhow!("an account has no id"))?,
            name: text(&a, "act", "name").unwrap_or_default(),
            kind: text(&a, "act", "type").unwrap_or_default(),
            parent: text(&a, "act", "parent"),
            commodity: commodity(&a, "act", "commodity"),
            hidden: slot_text(&s, "hidden").as_deref() == Some("true"),
            placeholder: slot_text(&s, "placeholder").as_deref() == Some("true"),
        });
    }

    let mut transactions = Vec::new();
    for t in children(&book, "gnc", "transaction") {
        let s = slots(&t, "trn");
        // GnuCash keeps the posted date as a plain date in a slot; the
        // timestamp's date part is the fallback.
        let date = s
            .iter()
            .find(|(k, _)| k == "date-posted")
            .and_then(|(_, v)| {
                v.children()
                    .find(|c| c.tag_name().name() == "gdate")
                    .and_then(|g| g.text())
            })
            .map(str::to_string)
            .or_else(|| child(&t, "trn", "date-posted").and_then(|d| text(&d, "ts", "date")))
            .map(|d| d.chars().take(10).collect::<String>())
            .ok_or_else(|| anyhow!("a transaction has no date"))?;
        let mut splits = Vec::new();
        if let Some(list) = child(&t, "trn", "splits") {
            for sp in children(&list, "trn", "split") {
                splits.push(Split {
                    account: text(&sp, "split", "account")
                        .ok_or_else(|| anyhow!("a split on {date} has no account"))?,
                    value: numeric(&text(&sp, "split", "value").unwrap_or_else(|| "0/1".into()))?,
                    quantity: numeric(
                        &text(&sp, "split", "quantity").unwrap_or_else(|| "0/1".into()),
                    )?,
                    memo: text(&sp, "split", "memo").map(|m| m.trim().to_string()),
                    action: text(&sp, "split", "action"),
                    reconciled: text(&sp, "split", "reconciled-state")
                        .and_then(|r| r.chars().next())
                        .unwrap_or('n'),
                });
            }
        }
        transactions.push(Txn {
            date,
            description: text(&t, "trn", "description").unwrap_or_default(),
            num: text(&t, "trn", "num").map(|n| n.trim().to_string()),
            notes: slot_text(&s, "notes"),
            currency: commodity(&t, "trn", "currency"),
            splits,
        });
    }

    // The book's currency: the one most transactions use, else the root's.
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    for t in &transactions {
        *counts.entry(t.currency.as_str()).or_default() += 1;
    }
    let currency = counts
        .into_iter()
        .max_by_key(|(c, n)| (*n, std::cmp::Reverse(*c)))
        .map(|(c, _)| c.to_string())
        .or_else(|| {
            accounts
                .iter()
                .find(|a| a.kind == "ROOT")
                .map(|a| a.commodity.clone())
        })
        .filter(|c| !c.is_empty())
        .ok_or_else(|| anyhow!("can't tell the book's currency"))?;

    let mut budgets = Vec::new();
    let mut empty_budgets = 0;
    for b in children(&book, "gnc", "budget") {
        if has_amounts(&b) {
            budgets.push(text(&b, "bgt", "name").unwrap_or_else(|| "unnamed".into()));
        } else {
            empty_budgets += 1;
        }
    }
    let mut prices = Vec::new();
    let mut other_prices = 0;
    if let Some(db) = child(&book, "gnc", "pricedb") {
        for p in db
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "price")
        {
            let cmdty = commodity(&p, "price", "commodity");
            let currency = commodity(&p, "price", "currency");
            let date = child(&p, "price", "time")
                .and_then(|t| text(&t, "ts", "date"))
                .map(|d| d.chars().take(10).collect());
            let value = text(&p, "price", "value").and_then(|v| numeric(&v).ok());
            match (date, value) {
                (Some(date), Some(value)) if !cmdty.contains(':') && !currency.contains(':') => {
                    prices.push(Price {
                        date,
                        commodity: cmdty,
                        currency,
                        value,
                    })
                }
                _ => other_prices += 1,
            }
        }
    }
    let business = book
        .children()
        .filter(|c| c.is_element() && c.tag_name().name().starts_with("Gnc"))
        .count();
    Ok(GnuCash {
        currency,
        accounts,
        transactions,
        budgets,
        empty_budgets,
        scheduled: children(&book, "gnc", "schedxaction").count(),
        prices,
        other_prices,
        business,
    })
}
