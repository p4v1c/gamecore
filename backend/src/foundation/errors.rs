//! The one error of the backend: a refusal a player reads, or a fault the log explains.

use axum::http::StatusCode;

#[derive(Debug)]
pub enum Error {
    /// The sentence is shown on the TV as it is.
    Refused { status: StatusCode, detail: String },
    /// Logged once with its causes. The page gets a plain 500.
    Failed(anyhow::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn refused(status: StatusCode, detail: impl Into<String>) -> Self {
        Self::Refused { status, detail: detail.into() }
    }

    /// 400.
    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::refused(StatusCode::BAD_REQUEST, detail)
    }

    /// 404.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::refused(StatusCode::NOT_FOUND, detail)
    }

    /// 409: something else is going on.
    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::refused(StatusCode::CONFLICT, detail)
    }

    /// 422: the body or the query has another shape.
    pub fn invalid(detail: impl Into<String>) -> Self {
        Self::refused(StatusCode::UNPROCESSABLE_ENTITY, detail)
    }

    /// 503: not now.
    pub fn unavailable(detail: impl Into<String>) -> Self {
        Self::refused(StatusCode::SERVICE_UNAVAILABLE, detail)
    }

    /// What a function answers until its package has written it.
    pub fn not_ready() -> Self {
        Self::unavailable("This part of GameCore is not ready yet.")
    }

    /// The words for a log line, or for an answer that quotes them.
    pub fn words(&self) -> String {
        match self {
            Self::Refused { detail, .. } => detail.clone(),
            Self::Failed(cause) => format!("{cause:#}"),
        }
    }
}

/// Anything `?` can meet is a fault, until somebody writes the refusal for it.
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(cause: E) -> Self {
        Self::Failed(cause.into())
    }
}
