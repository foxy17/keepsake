//! The error type shared by every crate.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(String),
    #[error("database error: {0}")]
    Db(String),
    #[error("inference error: {0}")]
    Inference(String),
    #[error("network error: {0}")]
    Net(String),
    #[error("not found")]
    NotFound,
    /// Carries a machine code, e.g. `"slug_taken"`.
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
