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
        }
    }

    pub const NAMES: &'static [&'static str] = &[
        "account.create",
        "account.update",
        "account.archive",
        "transaction.create",
        "transaction.update",
        "transaction.delete",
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
