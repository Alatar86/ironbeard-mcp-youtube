use reqwest::Client;

use crate::youtube::error::YouTubeError;

/// HTTP client for YouTube API requests.
///
/// Wraps a `reqwest::Client` with cookie support, appropriate timeouts,
/// and consent cookie handling for EU compliance.
pub struct YouTubeClient {
    http: Client,
}

impl YouTubeClient {
    /// Create a new YouTube client with cookie storage and 30-second timeout.
    pub fn new() -> Result<Self, YouTubeError> {
        let http = Client::builder()
            .cookie_store(true)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| YouTubeError::ParseError(format!("Failed to build HTTP client: {e}")))?;

        Ok(Self { http })
    }

    /// Ensure SOCS cookie is set for regional consent compliance.
    ///
    /// YouTube requires the SOCS=CAI cookie in some regions (e.g. EU)
    /// to bypass consent dialogs that would otherwise block scraping.
    pub async fn ensure_consent(&self) -> Result<(), YouTubeError> {
        let url = "https://www.youtube.com/";
        let response = self
            .http
            .get(url)
            .header("Cookie", "SOCS=CAI")
            .send()
            .await?;

        // Establish the cookie session; response body is not needed
        drop(response);
        Ok(())
    }

    pub(crate) fn client(&self) -> &Client {
        &self.http
    }
}
