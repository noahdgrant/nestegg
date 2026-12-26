use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{what} {id} not found")]
    NotFound { what: &'static str, id: String },

    #[error("invalid: {0}")]
    Invalid(String),

    #[error("query is not read-only; use an action to change data")]
    NotReadOnly,

    #[error("{0}")]
    Io(String),

    #[error(
        "the book {0} was moved, replaced or deleted while it was open, so this change was not saved; \
         close this Nestegg and start it on the book where it is now"
    )]
    BookGone(String),

    #[error("nothing to undo")]
    NothingToUndo,
}

impl Error {
    pub(crate) fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }

    pub(crate) fn not_found(what: &'static str, id: impl ToString) -> Self {
        Error::NotFound {
            what,
            id: id.to_string(),
        }
    }
}
