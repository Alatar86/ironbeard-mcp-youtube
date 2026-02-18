//! # ironbeard-mcp-youtube
//!
//! MCP (Model Context Protocol) server for fetching and formatting YouTube video transcripts.
//!
//! This crate provides:
//! - [`YouTubeTranscriptServer`] — MCP server exposing the `get_youtube_transcript` tool
//! - [`TranscriptService`] — High-level service orchestrating fetch, cache, and format
//! - [`OutputFormat`] — Supported output formats (plain, timestamped, SRT, JSON)
//! - [`youtube`] module — Low-level YouTube API client with retry logic

pub mod cache;
pub mod config;
pub mod processing;
pub mod server;
pub mod service;
pub mod youtube;

pub use config::Config;
pub use server::YouTubeTranscriptServer;
pub use service::{OutputFormat, SaveOutcome, TranscriptResult, TranscriptService};
