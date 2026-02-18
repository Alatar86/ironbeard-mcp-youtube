//! YouTube API client for fetching video transcripts.
//!
//! This module provides the core YouTube integration: video ID parsing,
//! HTTP client with cookie/consent handling, transcript fetching via the
//! ANDROID innertube `/player` API, and timedtext XML parsing.

pub mod api;
pub mod client;
pub mod error;
pub mod parser;
pub mod proto;
pub mod types;

pub use api::get_transcript;
pub use client::YouTubeClient;
pub use error::{Result, YouTubeError};
pub use types::{CaptionTrack, Chapter, PageData, RawTranscript, TranscriptLine, VideoMetadata};

use lazy_static::lazy_static;
use regex::Regex;

lazy_static! {
    static ref VIDEO_ID_REGEX: Regex =
        Regex::new(r"(?:youtube\.com/watch\?v=|youtu\.be/|youtube\.com/embed/)([a-zA-Z0-9_-]{11})")
            .unwrap();
}

/// Extract a YouTube video ID from a URL or raw 11-character ID string.
///
/// Supported formats:
/// - `https://www.youtube.com/watch?v=VIDEO_ID`
/// - `https://youtu.be/VIDEO_ID`
/// - `https://youtube.com/embed/VIDEO_ID`
/// - Raw 11-character video ID
///
/// Returns an error if the input doesn't match any recognized format.
pub fn parse_video_id(input: &str) -> Result<String> {
    let input = input.trim();

    // Try regex for URL formats
    if let Some(caps) = VIDEO_ID_REGEX.captures(input) {
        return Ok(caps[1].to_string());
    }

    // Check if it's a raw 11-char video ID
    if input.len() == 11
        && input
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Ok(input.to_string());
    }

    Err(YouTubeError::InvalidVideoId(input.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_standard_url() {
        assert_eq!(
            parse_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_standard_url_no_www() {
        assert_eq!(
            parse_video_id("https://youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_http_url() {
        assert_eq!(
            parse_video_id("http://youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_short_url() {
        assert_eq!(
            parse_video_id("https://youtu.be/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_embed_url() {
        assert_eq!(
            parse_video_id("https://youtube.com/embed/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_url_with_playlist() {
        assert_eq!(
            parse_video_id(
                "https://youtube.com/watch?v=dQw4w9WgXcQ&list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf"
            )
            .unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_url_with_timestamp() {
        assert_eq!(
            parse_video_id("https://youtube.com/watch?v=dQw4w9WgXcQ&t=123s").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn parse_raw_id() {
        assert_eq!(parse_video_id("dQw4w9WgXcQ").unwrap(), "dQw4w9WgXcQ");
    }

    #[test]
    fn parse_raw_id_with_hyphens_underscores() {
        assert_eq!(parse_video_id("a-B_c1D2e3f").unwrap(), "a-B_c1D2e3f");
    }

    #[test]
    fn parse_raw_id_with_whitespace_trimming() {
        assert_eq!(parse_video_id("  dQw4w9WgXcQ  ").unwrap(), "dQw4w9WgXcQ");
    }

    #[test]
    fn reject_invalid_url() {
        assert!(parse_video_id("https://example.com/video").is_err());
    }

    #[test]
    fn reject_too_short_id() {
        assert!(parse_video_id("abc").is_err());
    }

    #[test]
    fn reject_too_long_id() {
        assert!(parse_video_id("dQw4w9WgXcQx").is_err());
    }

    #[test]
    fn reject_empty_string() {
        assert!(parse_video_id("").is_err());
    }

    #[test]
    fn reject_id_with_invalid_chars() {
        assert!(parse_video_id("dQw4w9!gXcQ").is_err());
    }
}
