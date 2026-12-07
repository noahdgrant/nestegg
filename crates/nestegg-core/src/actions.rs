//! The typed actions that are the only way to change a book.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::{AccountKind, Posting};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "action")]
pub enum Action {
    #[serde(rename = "account.create")]
    AccountCreate {
        name: String,
        kind: AccountKind,
        #[serde(default)]
        parent_id: Option<i64>,
        /// Defaults to the book's currency.
        #[serde(default)]
        currency: Option<String>,
    },
    #[serde(rename = "account.update")]
    AccountUpdate {
        id: i64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        parent_id: Option<i64>,
    },
    #[serde(rename = "account.archive")]
    AccountArchive {
        id: i64,
        #[serde(default = "yes")]
        archived: bool,
    },
    #[serde(rename = "transaction.create")]
    TransactionCreate(TxnInput),
    #[serde(rename = "transaction.update")]
    TransactionUpdate(TxnUpdate),
    #[serde(rename = "transaction.delete")]
    TransactionDelete { id: i64 },
    /// Move a transaction's single category posting to another category.
    #[serde(rename = "transaction.set_category")]
    TransactionSetCategory { id: i64, category_id: i64 },
    /// Two entries for one transfer between your own accounts (each side
    /// imported from its account's CSV): merge `other_id` into `id`.
    #[serde(rename = "transaction.match_transfer")]
    TransactionMatchTransfer { id: i64, other_id: i64 },
    /// Stage parsed rows from a file, skip duplicates, create transactions.
    #[serde(rename = "import.rows")]
    ImportRows {
        account_id: i64,
        file_name: String,
        parser: String,
        rows: Vec<ImportRow>,
    },
    /// The book's currency. Only while the book has no transactions.
    #[serde(rename = "book.set_currency")]
    BookSetCurrency { currency: String },
    /// An exchange rate: one unit of `currency` was worth `rate` units of the
    /// book's currency on `date`.
    #[serde(rename = "price.set")]
    PriceSet {
        date: NaiveDate,
        currency: String,
        rate: f64,
    },
    #[serde(rename = "price.delete")]
    PriceDelete { date: NaiveDate, currency: String },
    #[serde(rename = "plugin.data.put")]
    PluginDataPut {
        plugin_id: String,
        collection: String,
        key: String,
        value: serde_json::Value,
    },
    #[serde(rename = "plugin.data.delete")]
    PluginDataDelete {
        plugin_id: String,
        collection: String,
        key: String,
    },
}

/// One row from a bank file, already parsed. `amount_cents` is from the
/// account's side: negative = money out.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImportRow {
    pub date: NaiveDate,
    pub amount_cents: i64,
    #[serde(default)]
    pub payee: String,
    #[serde(default)]
    pub memo: Option<String>,
    /// The bank's own transaction id, when the file has one.
    #[serde(default)]
    pub bank_id: Option<String>,
}

/// Something that happened, for plugins to react to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Event {
    pub name: String,
    pub payload: serde_json::Value,
}

fn yes() -> bool {
    true
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::AccountCreate { .. } => "account.create",
            Action::AccountUpdate { .. } => "account.update",
            Action::AccountArchive { .. } => "account.archive",
            Action::TransactionCreate(_) => "transaction.create",
            Action::TransactionUpdate(_) => "transaction.update",
            Action::TransactionDelete { .. } => "transaction.delete",
            Action::TransactionSetCategory { .. } => "transaction.set_category",
            Action::TransactionMatchTransfer { .. } => "transaction.match_transfer",
            Action::ImportRows { .. } => "import.rows",
            Action::BookSetCurrency { .. } => "book.set_currency",
            Action::PriceSet { .. } => "price.set",
            Action::PriceDelete { .. } => "price.delete",
            Action::PluginDataPut { .. } => "plugin.data.put",
            Action::PluginDataDelete { .. } => "plugin.data.delete",
        }
    }

    pub const NAMES: &'static [&'static str] = &[
        "account.create",
        "account.update",
        "account.archive",
        "transaction.create",
        "transaction.update",
        "transaction.delete",
        "transaction.set_category",
        "transaction.match_transfer",
        "import.rows",
        "book.set_currency",
        "price.set",
        "price.delete",
        "plugin.data.put",
        "plugin.data.delete",
    ];

    /// One line and an example per action, for help text and the agent guide.
    /// A test checks every example parses and every action has one.
    pub const EXAMPLES: &'static [(&'static str, &'static str, &'static str)] = &[
        (
            "account.create",
            "kind: asset, liability, income, expense or equity. Categories are income/expense accounts. currency defaults to the book's.",
            r#"{"name":"Groceries","kind":"expense","parent_id":null,"currency":null}"#,
        ),
        (
            "account.update",
            "Rename or move under a parent. Omitted fields are unchanged.",
            r#"{"id":3,"name":"Food"}"#,
        ),
        (
            "account.archive",
            "Hide an account (archived:false restores it).",
            r#"{"id":3,"archived":true}"#,
        ),
        (
            "transaction.create",
            "Simple form shown. Detailed form: \"postings\":[{\"account_id\",\"amount_cents\",\"value_cents\"?,\"memo\"?}] summing to 0. Between currencies, category_amount_cents is the category side's amount in its currency (a transfer of 1400.00 CAD that arrived as 1000.00 USD: amount_cents -140000, category_amount_cents 100000).",
            r#"{"date":"2026-11-02","payee":"NO FRILLS","account_id":2,"amount_cents":-8743,"category_id":3}"#,
        ),
        (
            "transaction.update",
            "Replace a transaction's fields and postings (same shapes as create).",
            r#"{"id":7,"date":"2026-11-02","payee":"NO FRILLS","account_id":2,"amount_cents":-8743,"category_id":3}"#,
        ),
        ("transaction.delete", "Delete a transaction.", r#"{"id":7}"#),
        (
            "transaction.set_category",
            "Move a transaction's one category posting to another category.",
            r#"{"id":7,"category_id":3}"#,
        ),
        (
            "transaction.match_transfer",
            "Merge two entries of one transfer between your own accounts, such as a card payment imported from both the chequing and the card CSV. other_id must be an uncategorized entry in one account; id an uncategorized entry in another, or a transfer that already has other_id's side. id becomes the transfer, other_id is deleted, and re-importing other_id's CSV row won't bring it back.",
            r#"{"id":7,"other_id":12}"#,
        ),
        (
            "import.rows",
            "Stage parsed bank rows; duplicates are skipped. Usually done by `nestegg import`.",
            r#"{"account_id":2,"file_name":"nov.csv","parser":"manual","rows":[{"date":"2026-11-02","amount_cents":-8743,"payee":"NO FRILLS","memo":null,"bank_id":null}]}"#,
        ),
        (
            "book.set_currency",
            "Set the book's currency (only while it has no transactions).",
            r#"{"currency":"CAD"}"#,
        ),
        (
            "price.set",
            "Record an exchange rate: 1 USD was worth 1.39 of the book's currency that day. Used to value postings in other currencies when no value is given, and to total balances.",
            r#"{"date":"2026-11-02","currency":"USD","rate":1.39}"#,
        ),
        (
            "price.delete",
            "Remove a recorded exchange rate.",
            r#"{"date":"2026-11-02","currency":"USD"}"#,
        ),
        (
            "plugin.data.put",
            "Store a plugin document (plugins normally use nestegg.db.put).",
            r#"{"plugin_id":"my-plugin","collection":"settings","key":"theme","value":{"color":"green"}}"#,
        ),
        (
            "plugin.data.delete",
            "Delete a plugin document.",
            r#"{"plugin_id":"my-plugin","collection":"settings","key":"theme"}"#,
        ),
    ];
}

/// A transaction as written by a person, plugin or agent. Give either `postings`
/// (detailed form) or `account_id` + `amount_cents` + optional `category_id`
/// (simple form). In simple form the amount is from the account's side:
/// negative = money out. A missing category means Uncategorized.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TxnInput {
    pub date: NaiveDate,
    #[serde(default)]
    pub payee: String,
    #[serde(default)]
    pub memo: Option<String>,
    #[serde(default)]
    pub postings: Option<Vec<Posting>>,
    #[serde(default)]
    pub account_id: Option<i64>,
    #[serde(default)]
    pub amount_cents: Option<i64>,
    #[serde(default)]
    pub category_id: Option<i64>,
    /// Simple form between currencies: the category side's amount, in its
    /// account's currency. Defaults to -amount_cents.
    #[serde(default)]
    pub category_amount_cents: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TxnUpdate {
    pub id: i64,
    #[serde(flatten)]
    pub input: TxnInput,
}

pub(crate) enum Body<'a> {
    Postings(&'a [Posting]),
    Simple {
        account_id: i64,
        amount_cents: i64,
        category_id: Option<i64>,
        category_amount_cents: Option<i64>,
    },
}

impl TxnInput {
    pub(crate) fn body(&self) -> Result<Body<'_>> {
        match (&self.postings, self.account_id, self.amount_cents) {
            (Some(p), None, None)
                if self.category_id.is_none() && self.category_amount_cents.is_none() =>
            {
                Ok(Body::Postings(p))
            }
            (None, Some(account_id), Some(amount_cents)) => Ok(Body::Simple {
                account_id,
                amount_cents,
                category_id: self.category_id,
                category_amount_cents: self.category_amount_cents,
            }),
            (Some(_), _, _) => Err(Error::invalid(
                "give either postings or account_id/amount_cents/category_id, not both",
            )),
            _ => Err(Error::invalid(
                "a transaction needs postings, or account_id and amount_cents",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_an_example_that_parses() {
        assert_eq!(Action::EXAMPLES.len(), Action::NAMES.len());
        for (name, _, example) in Action::EXAMPLES {
            assert!(Action::NAMES.contains(name), "{name}");
            let mut v: serde_json::Value = serde_json::from_str(example).unwrap();
            v["action"] = (*name).into();
            serde_json::from_value::<Action>(v).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
