use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Every failure the application can report.
///
/// [`Error::code`] is a stable identifier the interface uses to look up a
/// translated message, so `Display` texts are only meant for logs.
#[derive(Debug, Error)]
pub enum Error {
    #[error("{what} not found")]
    NotFound { what: &'static str },
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("the book was created by a newer version of BookMark")]
    NewerSchema,
    #[error("storage error: {0}")]
    Storage(String),
    #[error("an AI task is already running on this book")]
    Busy,
    #[error("no OpenRouter API key is configured")]
    MissingApiKey,
    #[error("the API key was rejected")]
    Unauthorized,
    #[error("not enough credits")]
    PaymentRequired,
    #[error("{0} cannot draw a picture from words")]
    CannotDraw(String),
    #[error("the provider refused the request: {0}")]
    Refused(String),
    #[error("too many requests")]
    RateLimited,
    #[error("network error: {0}")]
    Network(String),
    #[error("the model ended its answer without saying or doing anything")]
    NoAnswer,
    #[error("AI provider error: {0}")]
    Provider(String),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "not_found",
            Self::Invalid(_) => "invalid",
            Self::NewerSchema => "newer_schema",
            Self::Storage(_) => "storage",
            Self::Busy => "busy",
            Self::MissingApiKey => "missing_api_key",
            Self::Unauthorized => "unauthorized",
            Self::PaymentRequired => "payment_required",
            Self::CannotDraw(_) => "cannot_draw",
            Self::Refused(_) => "refused",
            Self::RateLimited => "rate_limited",
            Self::Network(_) => "network",
            Self::NoAnswer => "no_answer",
            Self::Provider(_) => "provider",
        }
    }

    pub fn storage(error: impl std::fmt::Display) -> Self {
        Self::Storage(error.to_string())
    }
}
