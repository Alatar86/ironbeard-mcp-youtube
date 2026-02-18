use thiserror::Error;

/// Errors that can occur when fetching YouTube transcripts.
#[derive(Error, Debug)]
pub enum YouTubeError {
    #[error("Video not found: {0}")]
    VideoNotFound(String),

    #[error("No captions available for this video")]
    NoCaptions,

    #[error("Captions disabled by video owner")]
    CaptionsDisabled,

    #[error("Language '{0}' not available. Available: {1:?}")]
    LanguageUnavailable(String, Vec<String>),

    #[error("Rate limited - try again later")]
    RateLimited,

    #[error("Failed to parse YouTube response: {0}")]
    ParseError(String),

    #[error("Invalid video ID or URL: {0}")]
    InvalidVideoId(String),

    #[error("Network error: {0}")]
    NetworkError(String),
}

impl From<reqwest::Error> for YouTubeError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_timeout() || err.is_connect() {
            YouTubeError::NetworkError(err.to_string())
        } else if err.is_status() {
            match err.status() {
                Some(status) if status.as_u16() == 429 => YouTubeError::RateLimited,
                Some(status) if status.as_u16() == 404 => {
                    YouTubeError::VideoNotFound("Unknown".to_string())
                }
                _ => YouTubeError::ParseError(format!("HTTP error: {err}")),
            }
        } else {
            YouTubeError::ParseError(err.to_string())
        }
    }
}

/// Convenience type alias for YouTube operations.
pub type Result<T> = std::result::Result<T, YouTubeError>;
