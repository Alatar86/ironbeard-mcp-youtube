use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::youtube::{TranscriptLine, VideoMetadata};

const DEFAULT_TTL_SECS: u64 = 7 * 24 * 3600; // 7 days
const CACHE_SCHEMA_VERSION: u32 = 2;

/// On-disk representation of a cached transcript.
#[derive(Debug, Serialize, Deserialize)]
struct CacheEntry {
    #[serde(default)]
    schema_version: u32, // Defaults to 0 for old entries
    video_id: String,
    language: String,
    cached_at_epoch: u64,
    lines: Vec<TranscriptLine>,
    #[serde(default)]
    metadata: Option<VideoMetadata>,
}

/// File-based transcript cache with TTL support.
pub struct TranscriptCache {
    dir: PathBuf,
    ttl: Duration,
}

impl TranscriptCache {
    /// Create a new cache using the given directory and TTL.
    pub fn new(cache_dir: PathBuf, ttl: Duration) -> std::io::Result<Self> {
        fs::create_dir_all(&cache_dir)?;
        Ok(Self {
            dir: cache_dir,
            ttl,
        })
    }

    /// Create a cache with the platform-default directory and 7-day TTL.
    pub fn default_location() -> std::io::Result<Self> {
        let dir = dirs::cache_dir()
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "No cache directory found")
            })?
            .join("ironbeard-mcp-youtube");
        Self::new(dir, Duration::from_secs(DEFAULT_TTL_SECS))
    }

    /// Look up a cached transcript. Returns `None` on miss or expiry.
    pub fn get(&self, video_id: &str, language: &str) -> Option<(Vec<TranscriptLine>, Option<VideoMetadata>)> {
        let path = self.cache_path(video_id, language);
        let data = fs::read_to_string(&path).ok()?;
        let entry: CacheEntry = serde_json::from_str(&data).ok()?;

        // Check schema version — invalidate stale entries
        if entry.schema_version != CACHE_SCHEMA_VERSION {
            tracing::info!(
                "Cache entry for {}:{} has schema v{}, expected v{} — invalidating",
                video_id, language, entry.schema_version, CACHE_SCHEMA_VERSION
            );
            let _ = fs::remove_file(&path);
            return None;
        }

        // Verify the entry matches (guards against hash collisions)
        if entry.video_id != video_id || entry.language != language {
            return None;
        }

        // Check TTL
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_secs();
        if now.saturating_sub(entry.cached_at_epoch) > self.ttl.as_secs() {
            // Expired — clean up
            let _ = fs::remove_file(&path);
            return None;
        }

        tracing::debug!("Cache hit for {}:{}", video_id, language);
        Some((entry.lines, entry.metadata))
    }

    /// Store a transcript in the cache.
    pub fn set(
        &self,
        video_id: &str,
        language: &str,
        lines: &[TranscriptLine],
        metadata: Option<&VideoMetadata>,
    ) -> std::io::Result<()> {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_secs();

        let entry = CacheEntry {
            schema_version: CACHE_SCHEMA_VERSION,
            video_id: video_id.to_string(),
            language: language.to_string(),
            cached_at_epoch: now,
            lines: lines.to_vec(),
            metadata: metadata.cloned(),
        };

        let json = serde_json::to_string_pretty(&entry).map_err(std::io::Error::other)?;

        let path = self.cache_path(video_id, language);
        fs::write(&path, json)?;
        tracing::debug!("Cached transcript for {}:{}", video_id, language);
        Ok(())
    }

    /// Remove all expired cache entries.
    pub fn clear_expired(&self) -> std::io::Result<u32> {
        let mut removed = 0u32;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_secs();

        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };

        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(data) = fs::read_to_string(&path) {
                if let Ok(cached) = serde_json::from_str::<CacheEntry>(&data) {
                    if now.saturating_sub(cached.cached_at_epoch) > self.ttl.as_secs() {
                        let _ = fs::remove_file(&path);
                        removed += 1;
                    }
                }
            }
        }

        tracing::debug!("Cleared {} expired cache entries", removed);
        Ok(removed)
    }

    /// Build the file path for a cache key.
    fn cache_path(&self, video_id: &str, language: &str) -> PathBuf {
        let hash = cache_key(video_id, language);
        self.dir.join(format!("{hash}.json"))
    }
}

/// SHA-256 hash of `video_id + language` as a hex string.
fn cache_key(video_id: &str, language: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(video_id.as_bytes());
    hasher.update(language.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube::VideoMetadata;
    use std::thread;

    fn sample_lines() -> Vec<TranscriptLine> {
        vec![
            TranscriptLine {
                text: "Hello world.".to_string(),
                start_seconds: 0.0,
                duration_seconds: 3.0,
            },
            TranscriptLine {
                text: "Second line.".to_string(),
                start_seconds: 3.0,
                duration_seconds: 2.5,
            },
        ]
    }

    fn sample_metadata() -> VideoMetadata {
        VideoMetadata {
            title: "Test Video".to_string(),
            author: "Test Author".to_string(),
            duration_seconds: 120,
            chapters: None,
        }
    }

    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_cache(ttl_secs: u64) -> TranscriptCache {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join("ironbeard-test-cache")
            .join(format!("{}_{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        TranscriptCache::new(dir, Duration::from_secs(ttl_secs)).unwrap()
    }

    #[test]
    fn cache_key_deterministic() {
        let a = cache_key("dQw4w9WgXcQ", "en");
        let b = cache_key("dQw4w9WgXcQ", "en");
        assert_eq!(a, b);
        assert_eq!(a.len(), 64); // SHA-256 hex = 64 chars
    }

    #[test]
    fn cache_key_different_inputs() {
        let a = cache_key("dQw4w9WgXcQ", "en");
        let b = cache_key("dQw4w9WgXcQ", "es");
        assert_ne!(a, b);
    }

    #[test]
    fn cache_miss_on_empty() {
        let cache = temp_cache(3600);
        assert!(cache.get("dQw4w9WgXcQ", "en").is_none());
    }

    #[test]
    fn cache_set_then_get() {
        let cache = temp_cache(3600);
        let lines = sample_lines();
        cache.set("vid1", "en", &lines, None).unwrap();

        let (cached, meta) = cache.get("vid1", "en").unwrap();
        assert_eq!(cached.len(), 2);
        assert_eq!(cached[0].text, "Hello world.");
        assert_eq!(cached[1].start_seconds, 3.0);
        assert!(meta.is_none());
    }

    #[test]
    fn cache_miss_different_language() {
        let cache = temp_cache(3600);
        cache.set("vid1", "en", &sample_lines(), None).unwrap();
        assert!(cache.get("vid1", "es").is_none());
    }

    #[test]
    fn cache_miss_different_video() {
        let cache = temp_cache(3600);
        cache.set("vid1", "en", &sample_lines(), None).unwrap();
        assert!(cache.get("vid2", "en").is_none());
    }

    #[test]
    fn cache_ttl_expiration() {
        // Use a 1-second TTL
        let cache = temp_cache(1);
        cache.set("vid1", "en", &sample_lines(), None).unwrap();

        // Should be present immediately
        assert!(cache.get("vid1", "en").is_some());

        // Wait for expiry
        thread::sleep(Duration::from_secs(2));
        assert!(cache.get("vid1", "en").is_none());
    }

    #[test]
    fn clear_expired_removes_old_entries() {
        let cache = temp_cache(1);
        cache.set("vid1", "en", &sample_lines(), None).unwrap();
        cache.set("vid2", "es", &sample_lines(), None).unwrap();

        thread::sleep(Duration::from_secs(2));

        // Add a fresh entry
        cache.set("vid3", "fr", &sample_lines(), None).unwrap();

        let removed = cache.clear_expired().unwrap();
        assert_eq!(removed, 2);

        // Fresh entry should survive
        assert!(cache.get("vid3", "fr").is_some());
    }

    #[test]
    fn clear_expired_on_empty_dir() {
        let cache = temp_cache(3600);
        let removed = cache.clear_expired().unwrap();
        assert_eq!(removed, 0);
    }

    #[test]
    fn cache_overwrites_existing() {
        let cache = temp_cache(3600);
        let lines1 = vec![TranscriptLine {
            text: "Original.".to_string(),
            start_seconds: 0.0,
            duration_seconds: 1.0,
        }];
        let lines2 = vec![TranscriptLine {
            text: "Updated.".to_string(),
            start_seconds: 0.0,
            duration_seconds: 1.0,
        }];

        cache.set("vid1", "en", &lines1, None).unwrap();
        cache.set("vid1", "en", &lines2, None).unwrap();

        let (cached, _) = cache.get("vid1", "en").unwrap();
        assert_eq!(cached[0].text, "Updated.");
    }

    #[test]
    fn cache_file_is_valid_json() {
        let cache = temp_cache(3600);
        cache.set("vid1", "en", &sample_lines(), None).unwrap();

        let path = cache.cache_path("vid1", "en");
        let data = fs::read_to_string(&path).unwrap();
        let entry: CacheEntry = serde_json::from_str(&data).unwrap();
        assert_eq!(entry.video_id, "vid1");
        assert_eq!(entry.language, "en");
        assert_eq!(entry.lines.len(), 2);
    }

    #[test]
    fn cache_metadata_round_trip() {
        let cache = temp_cache(3600);
        let meta = sample_metadata();
        cache.set("vid1", "en", &sample_lines(), Some(&meta)).unwrap();

        let (lines, cached_meta) = cache.get("vid1", "en").unwrap();
        assert_eq!(lines.len(), 2);
        let cached_meta = cached_meta.unwrap();
        assert_eq!(cached_meta.title, "Test Video");
        assert_eq!(cached_meta.author, "Test Author");
        assert_eq!(cached_meta.duration_seconds, 120);
    }

    #[test]
    fn cache_backward_compat_no_metadata() {
        // Old cache entries without schema_version are invalidated (version 0 != CURRENT)
        let cache = temp_cache(3600);
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let old_json = serde_json::json!({
            "video_id": "vid1",
            "language": "en",
            "cached_at_epoch": now,
            "lines": [
                {"text": "Hello.", "start_seconds": 0.0, "duration_seconds": 1.0}
            ]
        });
        let path = cache.cache_path("vid1", "en");
        fs::write(&path, serde_json::to_string_pretty(&old_json).unwrap()).unwrap();

        // Old entries are invalidated, not silently served with missing data
        assert!(cache.get("vid1", "en").is_none());
        assert!(!path.exists(), "Invalidated cache file should be deleted");
    }

    #[test]
    fn cache_rejects_old_schema_version() {
        let cache = temp_cache(3600);
        // Write an entry with schema_version 0 (simulating old binary)
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let old_json = serde_json::json!({
            "schema_version": 0,
            "video_id": "vid1",
            "language": "en",
            "cached_at_epoch": now,
            "lines": [
                {"text": "Hello.", "start_seconds": 0.0, "duration_seconds": 1.0}
            ]
        });
        let path = cache.cache_path("vid1", "en");
        fs::write(&path, serde_json::to_string_pretty(&old_json).unwrap()).unwrap();

        // Should return None — version mismatch invalidates the entry
        assert!(cache.get("vid1", "en").is_none());
        // File should be deleted
        assert!(!path.exists());
    }

    #[test]
    fn cache_rejects_entry_missing_schema_version() {
        let cache = temp_cache(3600);
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        // Old-format entry with no schema_version field at all
        let old_json = serde_json::json!({
            "video_id": "vid1",
            "language": "en",
            "cached_at_epoch": now,
            "lines": [
                {"text": "Hello.", "start_seconds": 0.0, "duration_seconds": 1.0}
            ]
        });
        let path = cache.cache_path("vid1", "en");
        fs::write(&path, serde_json::to_string_pretty(&old_json).unwrap()).unwrap();

        // schema_version defaults to 0 via serde(default), which != CURRENT, so rejected
        assert!(cache.get("vid1", "en").is_none());
        assert!(!path.exists());
    }
}
