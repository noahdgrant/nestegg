//! Nestegg core: the ledger and the rules that keep it correct.
//!
//! Everything that changes a book goes through [`Book::apply`] with a typed
//! [`Action`]; every change is logged with its inverse so it can be undone.
//! Reads go through [`Book::query`] over the stable `v_*` views.

mod actions;
pub mod backup;
mod book;
mod error;
pub mod export;
mod leftover;
mod model;
mod schema;

pub use actions::{Action, Event, ImportRow, TxnInput, TxnUpdate};
pub use book::{Applied, Book, Change, Ctx, QueryResult, UndoTarget};
pub use error::{Error, Result};
pub use model::{Account, AccountKind, Posting, Transaction, check_currency};
