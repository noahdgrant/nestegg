use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// What an account represents. Categories are `Income` and `Expense` accounts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Asset,
    Liability,
    Income,
    Expense,
    Equity,
}

impl AccountKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountKind::Asset => "asset",
            AccountKind::Liability => "liability",
            AccountKind::Income => "income",
            AccountKind::Expense => "expense",
            AccountKind::Equity => "equity",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "asset" => AccountKind::Asset,
            "liability" => AccountKind::Liability,
            "income" => AccountKind::Income,
            "expense" => AccountKind::Expense,
            "equity" => AccountKind::Equity,
            other => return Err(Error::invalid(format!("unknown account kind '{other}'"))),
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub kind: AccountKind,
    pub parent_id: Option<i64>,
    pub archived: bool,
    /// Set for accounts the core relies on, such as `uncategorized`.
    pub system_key: Option<String>,
}

/// One line of a transaction. Amounts are integer cents; positive increases
/// an asset or expense, negative increases a liability, income or equity.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Posting {
    pub account_id: i64,
    pub amount_cents: i64,
    #[serde(default)]
    pub memo: Option<String>,
    #[serde(default)]
    pub cleared: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Transaction {
    pub id: i64,
    pub date: NaiveDate,
    pub payee: String,
    pub memo: Option<String>,
    pub import_row_id: Option<i64>,
    pub postings: Vec<Posting>,
}
