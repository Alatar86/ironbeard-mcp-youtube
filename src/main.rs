use std::path::PathBuf;

use clap::Parser;
use ironbeard_mcp_youtube::{Config, YouTubeTranscriptServer};

/// YouTube Transcript MCP Server
#[derive(Parser, Debug)]
#[command(name = "ironbeard-mcp-youtube", version)]
struct Cli {
    /// Directory to save transcript .md files
    #[arg(long)]
    transcript_dir: Option<PathBuf>,

    /// Directory for transcript cache
    #[arg(long)]
    cache_dir: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let config = Config::new(cli.transcript_dir, cli.cache_dir)?;
    tracing::info!("Transcript directory: {:?}", config.transcript_dir);
    tracing::info!("Cache directory: {:?}", config.cache_dir);
    tracing::info!("Starting YouTube Transcript MCP Server");

    let server = YouTubeTranscriptServer::with_config(&config)?;
    server.run_stdio().await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn cli_no_args_defaults_to_none() {
        let cli = Cli::try_parse_from(["ironbeard-mcp-youtube"]).unwrap();
        assert!(cli.transcript_dir.is_none());
        assert!(cli.cache_dir.is_none());
    }

    #[test]
    fn cli_transcript_dir_parsed() {
        let cli = Cli::try_parse_from([
            "ironbeard-mcp-youtube",
            "--transcript-dir", "/some/path",
        ]).unwrap();
        assert_eq!(cli.transcript_dir.unwrap(), PathBuf::from("/some/path"));
    }

    #[test]
    fn cli_both_dirs_parsed() {
        let cli = Cli::try_parse_from([
            "ironbeard-mcp-youtube",
            "--transcript-dir", "/transcripts",
            "--cache-dir", "/cache",
        ]).unwrap();
        assert_eq!(cli.transcript_dir.unwrap(), PathBuf::from("/transcripts"));
        assert_eq!(cli.cache_dir.unwrap(), PathBuf::from("/cache"));
    }

    #[test]
    fn cli_path_with_spaces() {
        let cli = Cli::try_parse_from([
            "ironbeard-mcp-youtube",
            "--transcript-dir", "C:\\Users\\test\\My Documents\\AI Vault",
        ]).unwrap();
        assert_eq!(
            cli.transcript_dir.unwrap(),
            PathBuf::from("C:\\Users\\test\\My Documents\\AI Vault")
        );
    }
}
