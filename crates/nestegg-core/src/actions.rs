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
    /// Stage parsed rows from a file, skip duplicates, create transactions.
    #[serde(rename = "import.rows")]
    ImportRows {
        account_id: i64,
        file_name: String,
        parser: String,
        rows: Vec<ImportRow>,
    },
    #[serde(rename = "mod.data.put")]
    ModDataPut {
        mod_id: String,
        collection: String,
        key: String,
        value: serde_json::Value,
    },
    #[serde(rename = "mod.data.delete")]
    ModDataDelete {
        mod_id: String,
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

/// Something that happened, for mods to react to.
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
            Action::ImportRows { .. } => "import.rows",
            Action::ModDataPut { .. } => "mod.data.put",
            Action::ModDataDelete { .. } => "mod.data.delete",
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
        "import.rows",
        "mod.data.put",
        "mod.data.delete",
    ];

    /// One line and an example per action, for help text and the agent guide.
    /// A test checks every example parses and every action has one.
    pub const EXAMPLES: &'static [(&'static str, &'static str, &'static str)] = &[
        ("account.create", "kind: asset, liability, income, expense or equity. Categories are income/expense accounts.",
         r#"{"name":"Groceries","kind":"expense","parent_id":null}"#),
        ("account.update", "Rename or move under a parent. Omitted fields are unchanged.",
         r#"{"id":3,"name":"Food"}"#),
        ("account.archive", "Hide an account (archived:false restores it).",
         r#"{"id":3,"archived":true}"#),
        ("transaction.create", "Simple form shown. Detailed form: \"postings\":[{\"account_id\",\"amount_cents\",\"memo\"?}] summing to 0.",
         r#"{"date":"2026-11-02","payee":"NO FRILLS","account_id":2,"amount_cents":-8743,"category_id":3}"#),
        ("transaction.update", "Replace a transaction's fields and postings (same shapes as create).",
         r#"{"id":7,"date":"2026-11-02","payee":"NO FRILLS","account_id":2,"amount_cents":-8743,"category_id":3}"#),
        ("transaction.delete", "Delete a transaction.",
         r#"{"id":7}"#),
        ("transaction.set_category", "Move a transaction's one category posting to another category.",
         r#"{"id":7,"category_id":3}"#),
        ("import.rows", "Stage parsed bank rows; duplicates are skipped. Usually done by `nestegg import`.",
         r#"{"account_id":2,"file_name":"nov.csv","parser":"manual","rows":[{"date":"2026-11-02","amount_cents":-8743,"payee":"NO FRILLS","memo":null,"bank_id":null}]}"#),
        ("mod.data.put", "Store a mod document (mods normally use nestegg.db.put).",
         r#"{"mod_id":"my-mod","collection":"settings","key":"theme","value":{"color":"green"}}"#),
        ("mod.data.delete", "Delete a mod document.",
         r#"{"mod_id":"my-mod","collection":"settings","key":"theme"}"#),
    ];
}

/// A transaction as written by a person, mod or agent. Give either `postings`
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
    },
}

impl TxnInput {
    pub(crate) fn body(&self) -> Result<Body<'_>> {
        match (&self.postings, self.account_id, self.amount_cents) {
            (Some(p), None, None) if self.category_id.is_none() => Ok(Body::Postings(p)),
            (None, Some(account_id), Some(amount_cents)) => Ok(Body::Simple {
                account_id,
                amount_cents,
                category_id: self.category_id,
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
