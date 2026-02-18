use lazy_static::lazy_static;
use regex::Regex;
use serde_json::Value;

use crate::youtube::error::YouTubeError;
use crate::youtube::types::{CaptionTrack, Chapter, PageData, TranscriptLine, VideoMetadata};

lazy_static! {
    static ref INITIAL_PLAYER_RESPONSE_RE: Regex =
        Regex::new(r"var\s+ytInitialPlayerResponse\s*=\s*(\{.+?\})\s*;").unwrap();
    static ref YT_INITIAL_DATA_RE: Regex =
        Regex::new(r"var\s+ytInitialData\s*=\s*(\{.+?\})\s*;").unwrap();
}

/// Parse the video page HTML to extract player response data.
pub fn parse_page_data(html: &str, video_id: &str) -> Result<PageData, YouTubeError> {
    let player_json = extract_player_response(html)?;
    let player: Value = serde_json::from_str(&player_json)
        .map_err(|e| YouTubeError::ParseError(format!("Failed to parse player JSON: {e}")))?;

    // Check for playability errors
    check_playability(&player, video_id)?;

    let metadata = extract_metadata(&player)?;
    let caption_tracks = extract_caption_tracks(&player);

    // Try to extract chapters from ytInitialData
    let chapters = extract_chapters_from_html(html);
    let metadata = VideoMetadata {
        chapters: if chapters.is_empty() {
            metadata.chapters
        } else {
            Some(chapters)
        },
        ..metadata
    };

    Ok(PageData {
        video_id: video_id.to_string(),
        metadata,
        caption_tracks,
    })
}

/// Extract ytInitialPlayerResponse JSON string from page HTML.
fn extract_player_response(html: &str) -> Result<String, YouTubeError> {
    // Try the var assignment pattern first
    if let Some(caps) = INITIAL_PLAYER_RESPONSE_RE.captures(html) {
        return Ok(caps[1].to_string());
    }

    // Fallback: look for the JSON in a script element with different formatting
    // YouTube sometimes embeds it differently
    let marker = "ytInitialPlayerResponse = ";
    if let Some(start) = html.find(marker) {
        let json_start = start + marker.len();
        if let Some(json_str) = extract_json_object(&html[json_start..]) {
            return Ok(json_str);
        }
    }

    // Another fallback: YouTube sometimes uses ytInitialPlayerResponse within a script
    let marker2 = "ytInitialPlayerResponse\":";
    if let Some(start) = html.find(marker2) {
        let json_start = start + marker2.len();
        if let Some(json_str) = extract_json_object(&html[json_start..]) {
            return Ok(json_str);
        }
    }

    Err(YouTubeError::ParseError(
        "Could not find ytInitialPlayerResponse in page HTML".to_string(),
    ))
}

/// Extract a balanced JSON object from the start of a string.
fn extract_json_object(s: &str) -> Option<String> {
    let s = s.trim();
    if !s.starts_with('{') {
        return None;
    }

    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;

    for (i, ch) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }

        match ch {
            '\\' if in_string => escape = true,
            '"' => in_string = !in_string,
            '{' if !in_string => depth += 1,
            '}' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return Some(s[..=i].to_string());
                }
            }
            _ => {}
        }
    }

    None
}

/// Check if the video is playable.
fn check_playability(player: &Value, video_id: &str) -> Result<(), YouTubeError> {
    if let Some(status) = player.get("playabilityStatus") {
        let status_str = status.get("status").and_then(|s| s.as_str()).unwrap_or("");

        match status_str {
            "ERROR" => return Err(YouTubeError::VideoNotFound(video_id.to_string())),
            "LOGIN_REQUIRED" => {
                // Could be age-restricted or private
                let reason = status
                    .get("reason")
                    .and_then(|r| r.as_str())
                    .unwrap_or("Login required");
                return Err(YouTubeError::ParseError(format!(
                    "Video unavailable: {reason}"
                )));
            }
            "UNPLAYABLE" => {
                let reason = status
                    .get("reason")
                    .and_then(|r| r.as_str())
                    .unwrap_or("Video is unplayable");
                return Err(YouTubeError::ParseError(format!(
                    "Video unavailable: {reason}"
                )));
            }
            _ => {} // OK, LIVE_STREAM, etc.
        }
    }
    Ok(())
}

/// Extract video metadata from player response.
fn extract_metadata(player: &Value) -> Result<VideoMetadata, YouTubeError> {
    let details = player
        .get("videoDetails")
        .ok_or_else(|| YouTubeError::ParseError("Missing videoDetails".to_string()))?;

    let title = details
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("Unknown Title")
        .to_string();

    let author = details
        .get("author")
        .and_then(|a| a.as_str())
        .unwrap_or("Unknown Author")
        .to_string();

    let duration_seconds = details
        .get("lengthSeconds")
        .and_then(|d| d.as_str())
        .and_then(|d| d.parse::<u32>().ok())
        .unwrap_or(0);

    Ok(VideoMetadata {
        title,
        author,
        duration_seconds,
        chapters: None,
    })
}

/// Extract caption tracks from player response.
fn extract_caption_tracks(player: &Value) -> Vec<CaptionTrack> {
    let tracks = match player
        .get("captions")
        .and_then(|c| c.get("playerCaptionsTracklistRenderer"))
        .and_then(|r| r.get("captionTracks"))
        .and_then(|t| t.as_array())
    {
        Some(t) => t,
        None => return Vec::new(),
    };

    tracks
        .iter()
        .filter_map(|track| {
            let language_code = track.get("languageCode")?.as_str()?.to_string();
            let language_name = track
                .get("name")
                .and_then(|n| {
                    n.get("simpleText").or_else(|| {
                        n.get("runs")
                            .and_then(|r| r.get(0))
                            .and_then(|r| r.get("text"))
                    })
                })
                .and_then(|t| t.as_str())
                .unwrap_or(&language_code)
                .to_string();
            let base_url = track.get("baseUrl")?.as_str()?.to_string();
            let is_translatable = track
                .get("isTranslatable")
                .and_then(|t| t.as_bool())
                .unwrap_or(false);

            Some(CaptionTrack {
                language_code,
                language_name,
                base_url,
                is_translatable,
            })
        })
        .collect()
}

/// Try to extract chapters from ytInitialData in the page HTML.
fn extract_chapters_from_html(html: &str) -> Vec<Chapter> {
    let data_json = match YT_INITIAL_DATA_RE.captures(html) {
        Some(caps) => caps[1].to_string(),
        None => return Vec::new(),
    };

    let data: Value = match serde_json::from_str(&data_json) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    extract_chapters_from_initial_data(&data)
}

/// Walk the ytInitialData JSON to find chapter information.
fn extract_chapters_from_initial_data(data: &Value) -> Vec<Chapter> {
    // Chapters are in: engagementPanels[].engagementPanelSectionListRenderer
    //   .content.macroMarkersListRenderer.contents[].macroMarkersListItemRenderer
    let panels = match data.get("engagementPanels").and_then(|p| p.as_array()) {
        Some(p) => p,
        None => return Vec::new(),
    };

    for panel in panels {
        let contents = panel
            .get("engagementPanelSectionListRenderer")
            .and_then(|r| r.get("content"))
            .and_then(|c| c.get("macroMarkersListRenderer"))
            .and_then(|m| m.get("contents"))
            .and_then(|c| c.as_array());

        if let Some(items) = contents {
            let chapters: Vec<Chapter> = items
                .iter()
                .filter_map(|item| {
                    let renderer = item.get("macroMarkersListItemRenderer")?;
                    let title = renderer
                        .get("title")
                        .and_then(|t| t.get("simpleText"))
                        .and_then(|t| t.as_str())?
                        .to_string();
                    let start_seconds = renderer
                        .get("onTap")
                        .and_then(|o| o.get("watchEndpoint"))
                        .and_then(|w| w.get("startTimeSeconds"))
                        .and_then(|s| s.as_u64())? as u32;
                    Some(Chapter {
                        title,
                        start_seconds,
                    })
                })
                .collect();

            if !chapters.is_empty() {
                return chapters;
            }
        }
    }

    Vec::new()
}

/// Parse a `fmt=json3` caption response into transcript lines.
///
/// The json3 format contains an `events` array with entries like:
/// ```json
/// { "tStartMs": 1500, "dDurMs": 3000, "segs": [{"utf8": "Hello world"}] }
/// ```
pub fn parse_json3_transcript(json: &str) -> Result<Vec<TranscriptLine>, YouTubeError> {
    let data: Value = serde_json::from_str(json)
        .map_err(|e| YouTubeError::ParseError(format!("Failed to parse json3 response: {e}")))?;

    let events = data
        .get("events")
        .and_then(|e| e.as_array())
        .ok_or_else(|| {
            YouTubeError::ParseError("Missing 'events' array in json3 response".to_string())
        })?;

    let lines: Vec<TranscriptLine> = events
        .iter()
        .filter_map(|event| {
            // Skip events without segments (e.g. header events)
            let segs = event.get("segs")?.as_array()?;

            let text: String = segs
                .iter()
                .filter_map(|seg| seg.get("utf8").and_then(|u| u.as_str()))
                .collect::<Vec<_>>()
                .join("");

            let text = text.trim().to_string();
            if text.is_empty() || text == "\n" {
                return None;
            }

            let start_ms = event
                .get("tStartMs")
                .and_then(|t| t.as_f64())
                .unwrap_or(0.0);

            let duration_ms = event.get("dDurMs").and_then(|d| d.as_f64()).unwrap_or(0.0);

            Some(TranscriptLine {
                text,
                start_seconds: start_ms / 1000.0,
                duration_seconds: duration_ms / 1000.0,
            })
        })
        .collect();

    if lines.is_empty() {
        return Err(YouTubeError::NoCaptions);
    }

    Ok(lines)
}

/// Parse timedtext XML response into transcript lines.
///
/// The XML format uses `<p t="..." d="...">text</p>` elements where
/// `t` is start time in milliseconds and `d` is duration in milliseconds.
pub fn parse_timedtext_xml(xml: &str) -> Result<Vec<TranscriptLine>, YouTubeError> {
    lazy_static! {
        static ref PARAGRAPH_RE: Regex =
            Regex::new(r#"(?s)<p\s+t="(\d+)"\s+d="(\d+)"[^>]*>(.*?)</p>"#).unwrap();
        static ref HTML_TAG_RE: Regex = Regex::new(r"<[^>]+>").unwrap();
    }

    let lines: Vec<TranscriptLine> = PARAGRAPH_RE
        .captures_iter(xml)
        .filter_map(|caps| {
            let start_ms: f64 = caps[1].parse().ok()?;
            let duration_ms: f64 = caps[2].parse().ok()?;
            let raw_text = &caps[3];

            // Strip HTML tags and decode entities
            let text = HTML_TAG_RE.replace_all(raw_text, "").to_string();
            let text = decode_html_entities(&text);
            let text = text.trim().to_string();

            if text.is_empty() {
                return None;
            }

            Some(TranscriptLine {
                text,
                start_seconds: start_ms / 1000.0,
                duration_seconds: duration_ms / 1000.0,
            })
        })
        .collect();

    if lines.is_empty() {
        return Err(YouTubeError::NoCaptions);
    }

    Ok(lines)
}

/// Decode common HTML entities.
fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Parse a `/youtubei/v1/player` JSON response to extract metadata and caption tracks.
pub fn parse_player_response(json: &str, video_id: &str) -> Result<PageData, YouTubeError> {
    let player: Value = serde_json::from_str(json)
        .map_err(|e| YouTubeError::ParseError(format!("Failed to parse player JSON: {e}")))?;

    check_playability(&player, video_id)?;
    let metadata = extract_metadata(&player)?;
    let caption_tracks = extract_caption_tracks(&player);

    Ok(PageData {
        video_id: video_id.to_string(),
        metadata,
        caption_tracks,
    })
}

/// Parse the innertube get_transcript API JSON response into transcript lines.
pub fn parse_transcript_response(json: &str) -> Result<Vec<TranscriptLine>, YouTubeError> {
    let data: Value = serde_json::from_str(json)
        .map_err(|e| YouTubeError::ParseError(format!("Failed to parse transcript JSON: {e}")))?;

    // Navigate: actions[0].updateEngagementPanelAction.content
    //   .transcriptRenderer.body.transcriptBodyRenderer.cueGroups[]
    let cue_groups = data
        .get("actions")
        .and_then(|a| a.get(0))
        .and_then(|a| a.get("updateEngagementPanelAction"))
        .and_then(|a| a.get("content"))
        .and_then(|c| c.get("transcriptRenderer"))
        .and_then(|t| t.get("body"))
        .and_then(|b| b.get("transcriptBodyRenderer"))
        .and_then(|b| b.get("cueGroups"))
        .and_then(|c| c.as_array())
        .ok_or_else(|| {
            YouTubeError::ParseError("Could not find cueGroups in transcript response".to_string())
        })?;

    let lines: Vec<TranscriptLine> = cue_groups
        .iter()
        .filter_map(|group| {
            let cue = group
                .get("transcriptCueGroupRenderer")?
                .get("cues")?
                .get(0)?
                .get("transcriptCueRenderer")?;

            let text = cue
                .get("cue")
                .and_then(|c| c.get("simpleText"))
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string();

            let start_ms: f64 = cue
                .get("startOffsetMs")
                .and_then(|s| s.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.0);

            let duration_ms: f64 = cue
                .get("durationMs")
                .and_then(|d| d.as_str())
                .and_then(|d| d.parse().ok())
                .unwrap_or(0.0);

            Some(TranscriptLine {
                text,
                start_seconds: start_ms / 1000.0,
                duration_seconds: duration_ms / 1000.0,
            })
        })
        .collect();

    if lines.is_empty() {
        return Err(YouTubeError::NoCaptions);
    }

    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_object_simple() {
        let input = r#"{"key": "value"}; var x = 1;"#;
        let result = extract_json_object(input).unwrap();
        assert_eq!(result, r#"{"key": "value"}"#);
    }

    #[test]
    fn extract_json_object_nested() {
        let input = r#"{"a": {"b": "c"}, "d": 1}; rest"#;
        let result = extract_json_object(input).unwrap();
        assert_eq!(result, r#"{"a": {"b": "c"}, "d": 1}"#);
    }

    #[test]
    fn extract_json_object_with_escaped_quotes() {
        let input = r#"{"key": "val\"ue"};"#;
        let result = extract_json_object(input).unwrap();
        assert_eq!(result, r#"{"key": "val\"ue"}"#);
    }

    #[test]
    fn extract_json_object_not_json() {
        assert!(extract_json_object("not json").is_none());
    }

    #[test]
    fn parse_transcript_response_valid() {
        let json = r#"{
            "actions": [{
                "updateEngagementPanelAction": {
                    "content": {
                        "transcriptRenderer": {
                            "body": {
                                "transcriptBodyRenderer": {
                                    "cueGroups": [{
                                        "transcriptCueGroupRenderer": {
                                            "cues": [{
                                                "transcriptCueRenderer": {
                                                    "cue": {"simpleText": "Hello world"},
                                                    "startOffsetMs": "1500",
                                                    "durationMs": "3000"
                                                }
                                            }]
                                        }
                                    }, {
                                        "transcriptCueGroupRenderer": {
                                            "cues": [{
                                                "transcriptCueRenderer": {
                                                    "cue": {"simpleText": "Second line"},
                                                    "startOffsetMs": "4500",
                                                    "durationMs": "2000"
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }
                }
            }]
        }"#;

        let lines = parse_transcript_response(json).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello world");
        assert!((lines[0].start_seconds - 1.5).abs() < f64::EPSILON);
        assert!((lines[0].duration_seconds - 3.0).abs() < f64::EPSILON);
        assert_eq!(lines[1].text, "Second line");
        assert!((lines[1].start_seconds - 4.5).abs() < f64::EPSILON);
    }

    #[test]
    fn parse_transcript_response_empty_cues() {
        let json = r#"{
            "actions": [{
                "updateEngagementPanelAction": {
                    "content": {
                        "transcriptRenderer": {
                            "body": {
                                "transcriptBodyRenderer": {
                                    "cueGroups": []
                                }
                            }
                        }
                    }
                }
            }]
        }"#;

        let result = parse_transcript_response(json);
        assert!(matches!(result, Err(YouTubeError::NoCaptions)));
    }

    #[test]
    fn parse_transcript_response_invalid_json() {
        let result = parse_transcript_response("not json");
        assert!(matches!(result, Err(YouTubeError::ParseError(_))));
    }

    #[test]
    fn parse_transcript_response_missing_structure() {
        let json = r#"{"actions": []}"#;
        let result = parse_transcript_response(json);
        assert!(matches!(result, Err(YouTubeError::ParseError(_))));
    }

    #[test]
    fn extract_metadata_from_player_response() {
        let player: Value = serde_json::from_str(
            r#"{
            "videoDetails": {
                "title": "Test Video",
                "author": "Test Author",
                "lengthSeconds": "300"
            }
        }"#,
        )
        .unwrap();

        let metadata = extract_metadata(&player).unwrap();
        assert_eq!(metadata.title, "Test Video");
        assert_eq!(metadata.author, "Test Author");
        assert_eq!(metadata.duration_seconds, 300);
    }

    #[test]
    fn extract_caption_tracks_from_player_response() {
        let player: Value = serde_json::from_str(
            r#"{
            "captions": {
                "playerCaptionsTracklistRenderer": {
                    "captionTracks": [{
                        "languageCode": "en",
                        "name": {"simpleText": "English"},
                        "baseUrl": "https://example.com/timedtext",
                        "isTranslatable": true
                    }, {
                        "languageCode": "es",
                        "name": {"simpleText": "Spanish"},
                        "baseUrl": "https://example.com/timedtext2",
                        "isTranslatable": false
                    }]
                }
            }
        }"#,
        )
        .unwrap();

        let tracks = extract_caption_tracks(&player);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].language_code, "en");
        assert_eq!(tracks[0].language_name, "English");
        assert!(tracks[0].is_translatable);
        assert_eq!(tracks[1].language_code, "es");
    }

    #[test]
    fn extract_caption_tracks_missing() {
        let player: Value = serde_json::from_str(r#"{"videoDetails": {}}"#).unwrap();
        let tracks = extract_caption_tracks(&player);
        assert!(tracks.is_empty());
    }

    #[test]
    fn parse_json3_valid() {
        let json = r#"{
            "events": [
                {"tStartMs": 0, "dDurMs": 1000},
                {"tStartMs": 1500, "dDurMs": 3000, "segs": [{"utf8": "Hello world"}]},
                {"tStartMs": 4500, "dDurMs": 2000, "segs": [{"utf8": "Second "}, {"utf8": "line"}]}
            ]
        }"#;

        let lines = parse_json3_transcript(json).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello world");
        assert!((lines[0].start_seconds - 1.5).abs() < f64::EPSILON);
        assert!((lines[0].duration_seconds - 3.0).abs() < f64::EPSILON);
        assert_eq!(lines[1].text, "Second line");
        assert!((lines[1].start_seconds - 4.5).abs() < f64::EPSILON);
    }

    #[test]
    fn parse_json3_skips_empty_segments() {
        let json = r#"{
            "events": [
                {"tStartMs": 0, "dDurMs": 1000, "segs": [{"utf8": "\n"}]},
                {"tStartMs": 1000, "dDurMs": 1000, "segs": [{"utf8": "   "}]},
                {"tStartMs": 2000, "dDurMs": 1000, "segs": [{"utf8": "Real text"}]}
            ]
        }"#;

        let lines = parse_json3_transcript(json).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Real text");
    }

    #[test]
    fn parse_json3_empty_events() {
        let json = r#"{"events": []}"#;
        let result = parse_json3_transcript(json);
        assert!(matches!(result, Err(YouTubeError::NoCaptions)));
    }

    #[test]
    fn parse_json3_invalid_json() {
        let result = parse_json3_transcript("not json");
        assert!(matches!(result, Err(YouTubeError::ParseError(_))));
    }

    #[test]
    fn parse_timedtext_xml_valid() {
        let xml = r#"<?xml version="1.0" encoding="utf-8" ?><timedtext format="3">
<body>
<p t="1360" d="1680">[♪♪♪]</p>
<p t="18640" d="3240">♪ We&#39;re no strangers to love ♪</p>
<p t="22640" d="4320">♪ You know the rules
and so do I ♪</p>
</body>
</timedtext>"#;

        let lines = parse_timedtext_xml(xml).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "♪ We're no strangers to love ♪");
        assert!((lines[0].start_seconds - 1.36).abs() < 0.001);
        assert!((lines[0].duration_seconds - 1.68).abs() < 0.001);
    }

    #[test]
    fn parse_timedtext_xml_with_html_tags() {
        let xml = r#"<timedtext><body>
<p t="1000" d="2000">Hello <b>world</b></p>
</body></timedtext>"#;

        let lines = parse_timedtext_xml(xml).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Hello world");
    }

    #[test]
    fn parse_timedtext_xml_empty() {
        let xml = r#"<timedtext><body></body></timedtext>"#;
        let result = parse_timedtext_xml(xml);
        assert!(matches!(result, Err(YouTubeError::NoCaptions)));
    }

    #[test]
    fn decode_html_entities_works() {
        assert_eq!(decode_html_entities("it&#39;s &amp; that"), "it's & that");
        assert_eq!(decode_html_entities("&lt;tag&gt;"), "<tag>");
    }
}
