use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Content, ErrorData, Implementation, ServerCapabilities, ServerInfo};
use rmcp::{tool_handler, tool_router, ServerHandler};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::service::{OutputFormat, SaveOutcome, TranscriptService};
use crate::youtube;

/// MCP tool input parameters for `get_youtube_transcript`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct GetTranscriptParams {
    /// YouTube video URL or video ID (e.g., 'https://youtube.com/watch?v=dQw4w9WgXcQ' or 'dQw4w9WgXcQ')
    pub url: String,
    /// Language code (BCP-47, e.g., 'en', 'es', 'ja'). Defaults to the video's default language.
    pub language: Option<String>,
    /// Output format: plain, timestamped, srt, or json. Default: plain
    pub format: Option<String>,
}

/// MCP server exposing YouTube transcript tools.
pub struct YouTubeTranscriptServer {
    service: TranscriptService,
    tool_router: ToolRouter<Self>,
}

impl YouTubeTranscriptServer {
    pub fn new() -> Result<Self, anyhow::Error> {
        let config = Config::new(None, None)?;
        Self::with_config(&config)
    }

    pub fn with_config(config: &Config) -> Result<Self, anyhow::Error> {
        let service = TranscriptService::with_config(config)?;
        Ok(Self {
            service,
            tool_router: Self::tool_router(),
        })
    }

    pub async fn run_stdio(self) -> anyhow::Result<()> {
        use rmcp::transport::io::stdio;
        use rmcp::ServiceExt;

        let transport = stdio();
        let running = self
            .serve(transport)
            .await
            .map_err(|e| anyhow::anyhow!("MCP server initialization failed: {e}"))?;
        running.waiting().await?;
        Ok(())
    }
}

fn parse_format(s: Option<&str>) -> Result<OutputFormat, String> {
    match s {
        None | Some("plain") => Ok(OutputFormat::Plain),
        Some("timestamped") => Ok(OutputFormat::Timestamped),
        Some("srt") => Ok(OutputFormat::Srt),
        Some("json") => Ok(OutputFormat::Json),
        Some(other) => Err(format!(
            "Invalid format '{other}'. Must be one of: plain, timestamped, srt, json"
        )),
    }
}

#[tool_router]
impl YouTubeTranscriptServer {
    /// Fetch and format a YouTube video transcript. Supports multiple languages and output formats.
    #[rmcp::tool(
        name = "get_youtube_transcript",
        description = "Fetch and format YouTube video transcripts. Supports multiple languages and output formats (plain, timestamped, srt, json)."
    )]
    async fn get_youtube_transcript(
        &self,
        Parameters(params): Parameters<GetTranscriptParams>,
    ) -> Result<CallToolResult, ErrorData> {
        // Validate and parse video ID
        let video_id = youtube::parse_video_id(&params.url)
            .map_err(|e| ErrorData::invalid_params(e.to_string(), None))?;

        // Parse output format
        let format = parse_format(params.format.as_deref())
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        // Fetch transcript via service (includes caching)
        let result = self
            .service
            .get_transcript(&video_id, params.language.as_deref(), format)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

        // Build multi-content response: transcript + save status
        let mut contents = vec![Content::text(result.formatted_text)];
        match &result.save_outcome {
            SaveOutcome::Saved(path) => contents.push(Content::text(format!(
                "Transcript saved to: {}",
                path.display()
            ))),
            SaveOutcome::Failed(err) => contents.push(Content::text(format!(
                "Failed to save transcript file: {err}"
            ))),
            SaveOutcome::NotAttempted => {}
        }
        Ok(CallToolResult::success(contents))
    }
}

#[tool_handler]
impl ServerHandler for YouTubeTranscriptServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: Default::default(),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            server_info: Implementation {
                name: "ironbeard-mcp-youtube".to_string(),
                title: Some("YouTube Transcript Server".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                description: Some(
                    "MCP server for fetching and formatting YouTube video transcripts".to_string(),
                ),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "Use the get_youtube_transcript tool to fetch transcripts from YouTube videos. \
                 Provide a YouTube URL or video ID, optionally specify a language code and output format. \
                 Transcripts are automatically saved as .md files (default: ~/Documents/youtube-transcripts). \
                 Set the TRANSCRIPT_DIR environment variable to control the save location."
                    .to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_format_defaults_to_plain() {
        assert_eq!(parse_format(None).unwrap(), OutputFormat::Plain);
        assert_eq!(parse_format(Some("plain")).unwrap(), OutputFormat::Plain);
    }

    #[test]
    fn parse_format_all_variants() {
        assert_eq!(
            parse_format(Some("timestamped")).unwrap(),
            OutputFormat::Timestamped
        );
        assert_eq!(parse_format(Some("srt")).unwrap(), OutputFormat::Srt);
        assert_eq!(parse_format(Some("json")).unwrap(), OutputFormat::Json);
    }

    #[test]
    fn parse_format_invalid() {
        let err = parse_format(Some("xml")).unwrap_err();
        assert!(err.contains("Invalid format"));
        assert!(err.contains("xml"));
    }

    #[test]
    fn server_can_be_instantiated() {
        let server = YouTubeTranscriptServer::new().unwrap();
        let info = server.get_info();
        assert_eq!(info.server_info.name, "ironbeard-mcp-youtube");
    }

    #[test]
    fn server_exposes_tool() {
        let server = YouTubeTranscriptServer::new().unwrap();
        let info = server.get_info();
        assert!(info.capabilities.tools.is_some());
    }

    #[test]
    fn tool_schema_has_url_field() {
        let tool = YouTubeTranscriptServer::get_youtube_transcript_tool_attr();
        assert_eq!(tool.name.as_ref(), "get_youtube_transcript");
        let props = tool.input_schema.get("properties").unwrap();
        assert!(props.get("url").is_some());
        assert!(props.get("language").is_some());
        assert!(props.get("format").is_some());
    }

    #[test]
    fn tool_schema_url_is_required() {
        let tool = YouTubeTranscriptServer::get_youtube_transcript_tool_attr();
        let required = tool
            .input_schema
            .get("required")
            .and_then(|v| v.as_array())
            .unwrap();
        assert!(required.contains(&serde_json::Value::String("url".to_string())));
    }
}
