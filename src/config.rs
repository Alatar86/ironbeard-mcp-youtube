use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Config {
    pub transcript_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub request_delay: Duration,
}

impl Config {
    pub fn new(
        transcript_dir: Option<PathBuf>,
        cache_dir: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let transcript_dir = transcript_dir
            .or_else(|| std::env::var("TRANSCRIPT_DIR").ok().map(PathBuf::from))
            .or_else(|| dirs::document_dir().map(|d| d.join("youtube-transcripts")))
            .ok_or_else(|| anyhow::anyhow!("Could not determine transcript directory"))?;

        let cache_dir = cache_dir
            .or_else(|| dirs::cache_dir().map(|d| d.join("ironbeard-mcp-youtube")))
            .ok_or_else(|| anyhow::anyhow!("Could not determine cache directory"))?;

        Ok(Self {
            transcript_dir,
            cache_dir,
            request_delay: Duration::from_millis(1500),
        })
    }
}
