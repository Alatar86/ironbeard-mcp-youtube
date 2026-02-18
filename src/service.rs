use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::cache::TranscriptCache;
use crate::config::Config;
use crate::processing;
use crate::youtube::{self, TranscriptLine, VideoMetadata, YouTubeClient, YouTubeError};

/// Outcome of the markdown file save attempt.
#[derive(Debug, Clone)]
pub enum SaveOutcome {
    /// The file was saved successfully at this path.
    Saved(PathBuf),
    /// The save was attempted but failed with this error.
    Failed(String),
    /// No save was attempted (e.g., no metadata available from a legacy cache entry).
    NotAttempted,
}

/// Result of a transcript fetch, including the formatted text and save status.
///
/// Returns the formatted transcript in [`formatted_text`](Self::formatted_text) and
/// the outcome of the `.md` file save in [`save_outcome`](Self::save_outcome).
#[derive(Debug, Clone)]
pub struct TranscriptResult {
    /// The formatted transcript text in the requested output format.
    pub formatted_text: String,
    /// Whether and where the transcript was saved to disk.
    pub save_outcome: SaveOutcome,
}

/// Output format for the formatted transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// All text concatenated with spaces, no timestamps.
    Plain,
    /// Each line prefixed with `[HH:MM:SS]`.
    Timestamped,
    /// Standard SubRip subtitle format.
    Srt,
    /// Pretty-printed JSON array.
    Json,
}

/// High-level service that orchestrates fetching, caching, formatting, and saving.
pub struct TranscriptService {
    client: YouTubeClient,
    cache: TranscriptCache,
    transcript_dir: PathBuf,
}

impl TranscriptService {
    /// Create a service with platform-default directories and 7-day TTL.
    pub fn new() -> Result<Self, anyhow::Error> {
        let config = Config::new(None, None)?;
        Self::with_config(&config)
    }

    /// Create a service from an explicit Config.
    pub fn with_config(config: &Config) -> Result<Self, anyhow::Error> {
        let client = YouTubeClient::new()
            .map_err(|e| anyhow::anyhow!("Failed to create YouTube client: {e}"))?;
        let cache = TranscriptCache::new(config.cache_dir.clone(), Duration::from_secs(7 * 24 * 3600))
            .map_err(|e| anyhow::anyhow!("Failed to initialize cache: {e}"))?;
        Ok(Self {
            client,
            cache,
            transcript_dir: config.transcript_dir.clone(),
        })
    }

    /// Create a service with a custom cache directory and TTL.
    pub fn with_cache(cache_dir: PathBuf, ttl: Duration, transcript_dir: PathBuf) -> Result<Self, anyhow::Error> {
        let client = YouTubeClient::new()
            .map_err(|e| anyhow::anyhow!("Failed to create YouTube client: {e}"))?;
        let cache = TranscriptCache::new(cache_dir, ttl)
            .map_err(|e| anyhow::anyhow!("Failed to initialize cache: {e}"))?;
        Ok(Self {
            client,
            cache,
            transcript_dir,
        })
    }

    /// Fetch a transcript, using the cache when available, and return a
    /// [`TranscriptResult`] with the formatted text and save status.
    ///
    /// Flow: check cache -> fetch if miss -> cache result -> save markdown -> format -> return
    pub async fn get_transcript(
        &self,
        video_id: &str,
        language: Option<&str>,
        format: OutputFormat,
    ) -> Result<TranscriptResult, YouTubeError> {
        let lang_key = language.unwrap_or("default");

        // Check cache
        if let Some((lines, metadata)) = self.cache.get(video_id, lang_key) {
            tracing::info!("Cache hit for {}:{}", video_id, lang_key);
            let save_outcome = match metadata {
                Some(ref meta) => match save_markdown(&self.transcript_dir, video_id, lang_key, meta, &lines) {
                    Ok(path) => SaveOutcome::Saved(path),
                    Err(msg) => SaveOutcome::Failed(msg),
                },
                None => {
                    // Defensive: shouldn't happen with schema versioning, but don't silently skip
                    tracing::warn!("Cache hit for {}:{} unexpectedly missing metadata", video_id, lang_key);
                    SaveOutcome::Failed("Cache entry missing metadata".to_string())
                }
            };
            return Ok(TranscriptResult {
                formatted_text: format_lines(&lines, format),
                save_outcome,
            });
        }

        // Cache miss — fetch from YouTube
        tracing::info!("Cache miss for {}:{}, fetching", video_id, lang_key);
        let raw = youtube::get_transcript(&self.client, video_id, language).await?;

        // Cache the result (log but don't fail on cache write errors)
        let cache_lang = if raw.language_was_fallback {
            &raw.language
        } else {
            lang_key
        };
        if let Err(e) = self.cache.set(video_id, cache_lang, &raw.lines, Some(&raw.metadata)) {
            tracing::warn!("Failed to write cache: {}", e);
        }
        // Also cache under the originally requested key if different
        if cache_lang != lang_key {
            if let Err(e) = self.cache.set(video_id, lang_key, &raw.lines, Some(&raw.metadata)) {
                tracing::warn!("Failed to write fallback cache: {}", e);
            }
        }

        // Save markdown file
        let save_outcome = match save_markdown(&self.transcript_dir, video_id, lang_key, &raw.metadata, &raw.lines) {
            Ok(path) => SaveOutcome::Saved(path),
            Err(msg) => SaveOutcome::Failed(msg),
        };

        Ok(TranscriptResult {
            formatted_text: format_lines(&raw.lines, format),
            save_outcome,
        })
    }

    /// Remove expired cache entries.
    pub fn clear_expired_cache(&self) -> Result<u32, std::io::Error> {
        self.cache.clear_expired()
    }
}

/// Apply the requested output format to transcript lines.
fn format_lines(lines: &[TranscriptLine], format: OutputFormat) -> String {
    match format {
        OutputFormat::Plain => processing::merge_segments(lines),
        OutputFormat::Timestamped => processing::format_timestamped(lines),
        OutputFormat::Srt => processing::format_srt(lines),
        OutputFormat::Json => processing::format_json(lines),
    }
}

/// Generate markdown content with YAML frontmatter from transcript data.
fn generate_markdown(
    video_id: &str,
    language: &str,
    metadata: &VideoMetadata,
    lines: &[TranscriptLine],
) -> String {
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let duration_secs = metadata.duration_seconds;
    let h = duration_secs / 3600;
    let m = (duration_secs % 3600) / 60;
    let s = duration_secs % 60;
    let duration_formatted = format!("{h:02}:{m:02}:{s:02}");
    let date_saved = chrono::Utc::now().format("%Y-%m-%d").to_string();

    // Escape YAML string values that might contain special chars
    let title_yaml = yaml_escape(&metadata.title);
    let author_yaml = yaml_escape(&metadata.author);

    let body = processing::merge_segments(lines);

    format!(
        "---\ntitle: {title_yaml}\nauthor: {author_yaml}\nvideo_id: \"{video_id}\"\nurl: \"{url}\"\nlanguage: \"{language}\"\nduration: \"{duration_formatted}\"\nduration_seconds: {duration_secs}\ndate_saved: \"{date_saved}\"\n---\n\n# {title}\n\n{body}\n",
        title = metadata.title,
        title_yaml = title_yaml,
        author_yaml = author_yaml,
    )
}

/// Escape a string for YAML frontmatter: wrap in quotes if it contains special chars.
fn yaml_escape(s: &str) -> String {
    if s.contains(':') || s.contains('#') || s.contains('"') || s.contains('\'')
        || s.contains('\n') || s.starts_with(' ') || s.ends_with(' ')
    {
        // Double-quote and escape internal double quotes
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("\"{s}\"")
    }
}

/// Sanitize a string for use in filenames.
fn sanitize_for_filename(s: &str) -> String {
    // Strip filesystem-unsafe characters
    let cleaned: String = s
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();

    let cleaned = cleaned.trim().to_string();

    if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_alphanumeric()) {
        // Fallback for non-Latin or empty titles
        let slugified = slug::slugify(s);
        if slugified.is_empty() {
            return "untitled".to_string();
        }
        return truncate_to_bytes(&slugified, 196);
    }

    truncate_to_bytes(&cleaned, 196)
}

/// Truncate a string to fit within a byte limit without splitting a char.
fn truncate_to_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Build a filename from title and author.
fn build_filename(title: &str, author: &str) -> String {
    let safe_title = sanitize_for_filename(title);
    let safe_author = sanitize_for_filename(author);
    format!("{safe_title} - {safe_author}.md")
}

/// Save a markdown file to disk. Returns the path on success or an error message on failure.
fn save_markdown(
    transcript_dir: &PathBuf,
    video_id: &str,
    language: &str,
    metadata: &VideoMetadata,
    lines: &[TranscriptLine],
) -> Result<PathBuf, String> {
    let filename = build_filename(&metadata.title, &metadata.author);
    let path = transcript_dir.join(&filename);

    if let Err(e) = fs::create_dir_all(transcript_dir) {
        let msg = format!("Failed to create transcript directory {transcript_dir:?}: {e}");
        tracing::warn!("{}", msg);
        return Err(msg);
    }

    let content = generate_markdown(video_id, language, metadata, lines);

    if let Err(e) = fs::write(&path, &content) {
        let msg = format!("Failed to write transcript file {path:?}: {e}");
        tracing::warn!("{}", msg);
        Err(msg)
    } else {
        tracing::info!("Saved transcript to {:?}", path);
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_lines() -> Vec<TranscriptLine> {
        vec![
            TranscriptLine {
                text: "Hello.".to_string(),
                start_seconds: 1.0,
                duration_seconds: 2.0,
            },
            TranscriptLine {
                text: "World.".to_string(),
                start_seconds: 3.0,
                duration_seconds: 2.0,
            },
        ]
    }

    fn sample_metadata() -> VideoMetadata {
        VideoMetadata {
            title: "Test Video Title".to_string(),
            author: "Test Author".to_string(),
            duration_seconds: 3661,
            chapters: None,
        }
    }

    #[test]
    fn format_lines_plain() {
        let result = format_lines(&sample_lines(), OutputFormat::Plain);
        assert_eq!(result, "Hello. World.");
    }

    #[test]
    fn format_lines_timestamped() {
        let result = format_lines(&sample_lines(), OutputFormat::Timestamped);
        assert!(result.contains("[00:00:01] Hello."));
        assert!(result.contains("[00:00:03] World."));
    }

    #[test]
    fn format_lines_srt() {
        let result = format_lines(&sample_lines(), OutputFormat::Srt);
        assert!(result.contains("1\n00:00:01,000 --> 00:00:03,000\nHello."));
        assert!(result.contains("2\n00:00:03,000 --> 00:00:05,000\nWorld."));
    }

    #[test]
    fn format_lines_json() {
        let result = format_lines(&sample_lines(), OutputFormat::Json);
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["text"], "Hello.");
        assert_eq!(parsed[1]["start"], 3.0);
    }

    #[test]
    fn output_format_equality() {
        assert_eq!(OutputFormat::Plain, OutputFormat::Plain);
        assert_ne!(OutputFormat::Plain, OutputFormat::Srt);
    }

    #[test]
    fn generate_markdown_has_frontmatter() {
        let md = generate_markdown("abc123def45", "en", &sample_metadata(), &sample_lines());
        assert!(md.starts_with("---\n"));
        assert!(md.contains("title: \"Test Video Title\""));
        assert!(md.contains("author: \"Test Author\""));
        assert!(md.contains("video_id: \"abc123def45\""));
        assert!(md.contains("url: \"https://www.youtube.com/watch?v=abc123def45\""));
        assert!(md.contains("language: \"en\""));
        assert!(md.contains("duration: \"01:01:01\""));
        assert!(md.contains("duration_seconds: 3661"));
        assert!(md.contains("date_saved:"));
        assert!(md.contains("# Test Video Title"));
        assert!(md.contains("Hello. World."));
    }

    #[test]
    fn sanitize_strips_unsafe_chars() {
        assert_eq!(sanitize_for_filename("hello/world"), "helloworld");
        assert_eq!(sanitize_for_filename("a:b*c?d"), "abcd");
        assert_eq!(sanitize_for_filename("good title"), "good title");
    }

    #[test]
    fn sanitize_fallback_on_empty() {
        assert_eq!(sanitize_for_filename(""), "untitled");
        assert_eq!(sanitize_for_filename(":::"), "untitled");
    }

    #[test]
    fn sanitize_truncates_long_names() {
        let long_name = "a".repeat(300);
        let result = sanitize_for_filename(&long_name);
        assert!(result.len() <= 196);
    }

    #[test]
    fn build_filename_format() {
        let name = build_filename("My Video", "Some Author");
        assert_eq!(name, "My Video - Some Author.md");
    }

    #[test]
    fn yaml_escape_simple() {
        assert_eq!(yaml_escape("hello"), "\"hello\"");
    }

    #[test]
    fn yaml_escape_special_chars() {
        assert_eq!(yaml_escape("title: with colon"), "\"title: with colon\"");
        assert_eq!(yaml_escape("has \"quotes\""), "\"has \\\"quotes\\\"\"");
    }

    #[test]
    fn save_markdown_creates_file() {
        let dir = std::env::temp_dir()
            .join("ironbeard-test-md")
            .join(format!("save_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let result = save_markdown(&dir, "vid123456789", "en", &sample_metadata(), &sample_lines());
        assert!(result.is_ok(), "save_markdown should succeed");
        let path = result.unwrap();

        let expected_path = dir.join("Test Video Title - Test Author.md");
        assert_eq!(path, expected_path);
        assert!(expected_path.exists(), "Markdown file should exist at {:?}", expected_path);

        let content = fs::read_to_string(&expected_path).unwrap();
        assert!(content.contains("---"));
        assert!(content.contains("# Test Video Title"));
        assert!(content.contains("Hello. World."));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_markdown_returns_error_on_bad_dir() {
        // Use a path that can't be created (nested under a file, not a dir)
        let file_as_dir = std::env::temp_dir()
            .join("ironbeard-test-md")
            .join(format!("fakefile_{}", std::process::id()));
        // Create a file where a directory is expected
        let _ = fs::create_dir_all(file_as_dir.parent().unwrap());
        fs::write(&file_as_dir, "not a directory").unwrap();

        let bad_dir = file_as_dir.join("subdir");
        let result = save_markdown(&bad_dir, "vid123", "en", &sample_metadata(), &sample_lines());
        assert!(result.is_err(), "save_markdown should fail when dir creation fails");
        let err = result.unwrap_err();
        assert!(err.contains("Failed to create transcript directory"), "Error should mention directory: {err}");

        let _ = fs::remove_dir_all(file_as_dir.parent().unwrap());
    }
}
