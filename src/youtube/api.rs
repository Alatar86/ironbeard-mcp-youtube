use std::time::Duration;

use serde_json::json;
use tokio::time::sleep;

use crate::youtube::client::YouTubeClient;
use crate::youtube::error::YouTubeError;
use crate::youtube::parser;
use crate::youtube::types::{CaptionTrack, PageData, RawTranscript, TranscriptLine};

/// Maximum number of retry attempts for transient network failures.
const MAX_RETRIES: u32 = 3;

/// Base delay for exponential backoff (1s, 2s, 4s).
const BASE_DELAY_MS: u64 = 1000;

/// Default Android YouTube app version for innertube requests.
/// YouTube deprecates old versions over time (deprecated versions get
/// HTTP 400 "Precondition check failed"). Current values are tracked in
/// yt-dlp's INNERTUBE_CLIENTS['android'].
const DEFAULT_CLIENT_VERSION: &str = "21.02.35";

/// Env var that overrides [`DEFAULT_CLIENT_VERSION`] without recompiling.
const CLIENT_VERSION_ENV: &str = "YT_CLIENT_VERSION";

/// Android SDK level reported in the innertube client context.
const ANDROID_SDK_VERSION: u32 = 30;

/// Android OS version reported in the client context and User-Agent.
const ANDROID_OS_VERSION: &str = "11";

/// The Android client version in effect: `YT_CLIENT_VERSION` if set and
/// non-empty, otherwise [`DEFAULT_CLIENT_VERSION`].
fn client_version() -> String {
    resolve_client_version(std::env::var(CLIENT_VERSION_ENV).ok())
}

fn resolve_client_version(env_override: Option<String>) -> String {
    match env_override {
        Some(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => DEFAULT_CLIENT_VERSION.to_string(),
    }
}

/// Android YouTube app User-Agent for the given client version.
fn user_agent_for(version: &str) -> String {
    format!("com.google.android.youtube/{version} (Linux; U; Android {ANDROID_OS_VERSION}) gzip")
}

/// Map a non-success player API status to an error. HTTP 400 almost always
/// means YouTube deprecated the client version we impersonate, so point the
/// user at the env var override instead of surfacing a bare status code.
fn player_http_error(status: reqwest::StatusCode, version: &str) -> YouTubeError {
    if status == reqwest::StatusCode::BAD_REQUEST {
        YouTubeError::ParseError(format!(
            "Player API returned HTTP 400 — the Android client version in use ({version}) \
             is likely outdated and deprecated by YouTube. Set the {CLIENT_VERSION_ENV} \
             environment variable to a current version (see yt-dlp's \
             INNERTUBE_CLIENTS['android']) to override it without recompiling."
        ))
    } else {
        YouTubeError::ParseError(format!("Player API returned HTTP {status}"))
    }
}

/// Fetch a transcript for a YouTube video.
///
/// Orchestrates the full flow:
/// 1. Call the innertube `/player` API to get metadata and caption track URLs
/// 2. Resolve the requested language against available tracks
/// 3. Fetch the transcript XML from the caption track's base URL
/// 4. Parse the XML into structured transcript lines
///
/// Network requests are retried up to 3 times with exponential backoff
/// for transient errors (timeouts, connection failures, rate limiting).
pub async fn get_transcript(
    client: &YouTubeClient,
    video_id: &str,
    language: Option<&str>,
) -> Result<RawTranscript, YouTubeError> {
    tracing::debug!("Fetching transcript for video: {}", video_id);

    // Step 1: Get caption tracks via /player API
    let page_data = fetch_player_data(client, video_id).await?;

    tracing::debug!(
        "Found {} caption tracks for '{}'",
        page_data.caption_tracks.len(),
        page_data.metadata.title
    );

    if page_data.caption_tracks.is_empty() {
        return Err(YouTubeError::NoCaptions);
    }

    // Step 2: Resolve language
    let (track, was_fallback) = resolve_language(language, &page_data.caption_tracks)?;
    let resolved_language = track.language_code.clone();
    let base_url = track.base_url.clone();

    tracing::debug!(
        "Using language: {} (fallback: {})",
        resolved_language,
        was_fallback
    );

    // Step 3: Fetch transcript XML from caption track URL
    let lines = fetch_transcript_xml(client, &base_url).await?;

    tracing::debug!("Fetched {} transcript lines", lines.len());

    Ok(RawTranscript {
        lines,
        metadata: page_data.metadata,
        language: resolved_language,
        language_was_fallback: was_fallback,
    })
}

/// Returns `true` if the error is transient and the request should be retried.
fn is_retryable(err: &YouTubeError) -> bool {
    matches!(
        err,
        YouTubeError::NetworkError(_) | YouTubeError::RateLimited
    )
}

/// Execute an async operation with exponential backoff retry.
///
/// Retries up to `MAX_RETRIES` times for transient errors (network errors,
/// rate limiting). Non-retryable errors are returned immediately.
async fn with_retry<F, Fut, T>(operation: &str, f: F) -> Result<T, YouTubeError>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T, YouTubeError>>,
{
    let mut last_err = None;
    for attempt in 0..=MAX_RETRIES {
        match f().await {
            Ok(result) => return Ok(result),
            Err(err) if attempt < MAX_RETRIES && is_retryable(&err) => {
                let delay = Duration::from_millis(BASE_DELAY_MS * 2u64.pow(attempt));
                tracing::warn!(
                    "{} failed (attempt {}/{}): {}. Retrying in {:?}",
                    operation,
                    attempt + 1,
                    MAX_RETRIES + 1,
                    err,
                    delay
                );
                sleep(delay).await;
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap())
}

/// Fetch video metadata and caption tracks via the innertube `/player` API.
///
/// Uses the ANDROID client to get caption URLs that work without PoToken.
/// Retries transient network errors with exponential backoff.
async fn fetch_player_data(
    client: &YouTubeClient,
    video_id: &str,
) -> Result<PageData, YouTubeError> {
    with_retry("Player API fetch", || async {
        let url = "https://www.youtube.com/youtubei/v1/player";
        let version = client_version();

        let body = json!({
            "context": {
                "client": {
                    "hl": "en",
                    "gl": "US",
                    "clientName": "ANDROID",
                    "clientVersion": version,
                    "androidSdkVersion": ANDROID_SDK_VERSION,
                    "osName": "Android",
                    "osVersion": ANDROID_OS_VERSION
                }
            },
            "videoId": video_id
        });

        tracing::debug!("Fetching player data for video: {}", video_id);

        let response = client
            .client()
            .post(url)
            .header("Content-Type", "application/json")
            .header("User-Agent", user_agent_for(&version))
            .json(&body)
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            return Err(player_http_error(status, &version));
        }

        let json_text = response.text().await.map_err(|e| {
            YouTubeError::ParseError(format!("Failed to read player response: {e}"))
        })?;

        parser::parse_player_response(&json_text, video_id)
    })
    .await
}

/// Fetch transcript XML from a caption track's timedtext URL.
///
/// Retries transient network errors with exponential backoff.
async fn fetch_transcript_xml(
    client: &YouTubeClient,
    base_url: &str,
) -> Result<Vec<TranscriptLine>, YouTubeError> {
    with_retry("Transcript XML fetch", || async {
        tracing::debug!("Fetching transcript XML");

        let response = client
            .client()
            .get(base_url)
            .header("User-Agent", user_agent_for(&client_version()))
            .send()
            .await?;

        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(YouTubeError::RateLimited);
        }
        if !status.is_success() {
            return Err(YouTubeError::ParseError(format!(
                "Caption fetch returned HTTP {status}"
            )));
        }

        let xml_text = response.text().await.map_err(|e| {
            YouTubeError::ParseError(format!("Failed to read caption response: {e}"))
        })?;

        if xml_text.is_empty() {
            return Err(YouTubeError::NoCaptions);
        }

        parser::parse_timedtext_xml(&xml_text)
    })
    .await
}

/// Resolve a requested language against available caption tracks.
///
/// Strategy:
/// 1. No language requested -> use first available track
/// 2. Exact match on language_code -> use it
/// 3. Prefix match (e.g., "en" matches "en-US") -> use it
/// 4. No match -> fall back to first available, set was_fallback=true
fn resolve_language<'a>(
    requested: Option<&str>,
    available: &'a [CaptionTrack],
) -> Result<(&'a CaptionTrack, bool), YouTubeError> {
    if available.is_empty() {
        return Err(YouTubeError::NoCaptions);
    }

    let requested = match requested {
        Some(lang) => lang,
        None => return Ok((&available[0], false)),
    };

    // Exact match
    if let Some(track) = available.iter().find(|t| t.language_code == requested) {
        return Ok((track, false));
    }

    // Prefix match: "en" matches "en-US", or "en-US" matches "en"
    if let Some(track) = available
        .iter()
        .find(|t| t.language_code.starts_with(requested) || requested.starts_with(&t.language_code))
    {
        return Ok((track, false));
    }

    // Fallback to first available
    tracing::debug!(
        "Language '{}' not available, falling back to '{}'",
        requested,
        available[0].language_code
    );

    Ok((&available[0], true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_track(code: &str, name: &str) -> CaptionTrack {
        CaptionTrack {
            language_code: code.to_string(),
            language_name: name.to_string(),
            base_url: String::new(),
            is_translatable: false,
        }
    }

    #[test]
    fn resolve_no_language_requested() {
        let tracks = vec![make_track("en", "English"), make_track("es", "Spanish")];
        let (track, fallback) = resolve_language(None, &tracks).unwrap();
        assert_eq!(track.language_code, "en");
        assert!(!fallback);
    }

    #[test]
    fn resolve_exact_match() {
        let tracks = vec![make_track("en", "English"), make_track("es", "Spanish")];
        let (track, fallback) = resolve_language(Some("es"), &tracks).unwrap();
        assert_eq!(track.language_code, "es");
        assert!(!fallback);
    }

    #[test]
    fn resolve_prefix_match_short_to_long() {
        let tracks = vec![make_track("en-US", "English (US)")];
        let (track, fallback) = resolve_language(Some("en"), &tracks).unwrap();
        assert_eq!(track.language_code, "en-US");
        assert!(!fallback);
    }

    #[test]
    fn resolve_prefix_match_long_to_short() {
        let tracks = vec![make_track("en", "English")];
        let (track, fallback) = resolve_language(Some("en-US"), &tracks).unwrap();
        assert_eq!(track.language_code, "en");
        assert!(!fallback);
    }

    #[test]
    fn resolve_fallback() {
        let tracks = vec![make_track("en", "English"), make_track("es", "Spanish")];
        let (track, fallback) = resolve_language(Some("fr"), &tracks).unwrap();
        assert_eq!(track.language_code, "en");
        assert!(fallback);
    }

    #[test]
    fn resolve_empty_tracks() {
        let tracks: Vec<CaptionTrack> = Vec::new();
        let result = resolve_language(Some("en"), &tracks);
        assert!(matches!(result, Err(YouTubeError::NoCaptions)));
    }

    #[test]
    fn client_version_defaults_when_no_override() {
        assert_eq!(resolve_client_version(None), DEFAULT_CLIENT_VERSION);
        assert_eq!(
            resolve_client_version(Some("  ".to_string())),
            DEFAULT_CLIENT_VERSION
        );
    }

    #[test]
    fn client_version_env_override_wins() {
        assert_eq!(
            resolve_client_version(Some("22.10.01".to_string())),
            "22.10.01"
        );
    }

    #[test]
    fn user_agent_derived_from_version() {
        assert_eq!(
            user_agent_for("21.02.35"),
            "com.google.android.youtube/21.02.35 (Linux; U; Android 11) gzip"
        );
        assert_eq!(
            user_agent_for("22.10.01"),
            "com.google.android.youtube/22.10.01 (Linux; U; Android 11) gzip"
        );
    }

    #[test]
    fn player_http_400_mentions_outdated_client_and_env_var() {
        let err = player_http_error(reqwest::StatusCode::BAD_REQUEST, "21.02.35");
        let msg = err.to_string();
        assert!(
            msg.contains("400"),
            "message should mention HTTP 400: {msg}"
        );
        assert!(
            msg.contains("outdated") || msg.contains("deprecated"),
            "message should explain the client version is likely outdated: {msg}"
        );
        assert!(
            msg.contains("YT_CLIENT_VERSION"),
            "message should mention the env var override: {msg}"
        );
        assert!(
            msg.contains("21.02.35"),
            "message should include the version in use: {msg}"
        );
    }

    #[test]
    fn player_http_error_other_statuses_stay_generic() {
        let err = player_http_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR, "21.02.35");
        let msg = err.to_string();
        assert!(
            msg.contains("500"),
            "message should mention the status: {msg}"
        );
        assert!(
            !msg.contains("YT_CLIENT_VERSION"),
            "non-400 errors should not blame the client version: {msg}"
        );
    }

    #[test]
    fn network_error_is_retryable() {
        assert!(is_retryable(&YouTubeError::NetworkError(
            "timeout".to_string()
        )));
        assert!(is_retryable(&YouTubeError::RateLimited));
    }

    #[test]
    fn non_network_error_is_not_retryable() {
        assert!(!is_retryable(&YouTubeError::NoCaptions));
        assert!(!is_retryable(&YouTubeError::VideoNotFound("x".to_string())));
        assert!(!is_retryable(&YouTubeError::InvalidVideoId(
            "x".to_string()
        )));
        assert!(!is_retryable(&YouTubeError::ParseError("x".to_string())));
    }
}
