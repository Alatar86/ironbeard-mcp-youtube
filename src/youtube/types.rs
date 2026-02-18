use serde::{Deserialize, Serialize};

/// A single line/segment of a transcript with timing information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptLine {
    /// The caption text content (HTML entities already decoded).
    pub text: String,
    /// Start time in seconds from the beginning of the video.
    pub start_seconds: f64,
    /// Duration of this segment in seconds.
    pub duration_seconds: f64,
}

/// A chapter marker within a video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    /// Chapter title as defined by the video creator.
    pub title: String,
    /// Start time of the chapter in whole seconds.
    pub start_seconds: u32,
}

/// Metadata about a YouTube video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoMetadata {
    /// Video title.
    pub title: String,
    /// Channel/author name.
    pub author: String,
    /// Total video duration in seconds.
    pub duration_seconds: u32,
    /// Chapter markers, if the video has them.
    pub chapters: Option<Vec<Chapter>>,
}

/// The complete result of fetching a transcript, including metadata.
#[derive(Debug, Clone)]
pub struct RawTranscript {
    /// The transcript lines in chronological order.
    pub lines: Vec<TranscriptLine>,
    /// Video metadata (title, author, duration, chapters).
    pub metadata: VideoMetadata,
    /// The resolved language code (e.g., "en", "es").
    pub language: String,
    /// `true` if the requested language wasn't available and a fallback was used.
    pub language_was_fallback: bool,
}

/// Data extracted from the YouTube `/player` API response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageData {
    /// The YouTube video ID.
    pub video_id: String,
    /// Video metadata.
    pub metadata: VideoMetadata,
    /// Available caption tracks for this video.
    pub caption_tracks: Vec<CaptionTrack>,
}

/// A single caption track available for a video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptionTrack {
    /// BCP-47 language code (e.g., "en", "es", "en-US").
    pub language_code: String,
    /// Human-readable language name (e.g., "English", "Spanish").
    pub language_name: String,
    /// URL to fetch the timedtext XML for this track.
    pub base_url: String,
    /// Whether this track can be auto-translated to other languages.
    pub is_translatable: bool,
}
