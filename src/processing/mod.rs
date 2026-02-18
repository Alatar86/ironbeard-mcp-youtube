use crate::youtube::TranscriptLine;
use serde_json::json;

/// Convert seconds to `HH:MM:SS` format (zero-padded).
pub fn format_timestamp(seconds: f64) -> String {
    let total_secs = seconds.floor() as u64;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Convert seconds to SRT timestamp `HH:MM:SS,mmm`.
fn format_srt_timestamp(seconds: f64) -> String {
    let total_secs = seconds.floor() as u64;
    let millis = ((seconds - seconds.floor()) * 1000.0).round() as u64;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    format!("{h:02}:{m:02}:{s:02},{millis:03}")
}

/// Concatenate all segment text with spaces. No timestamps.
pub fn merge_segments(segments: &[TranscriptLine]) -> String {
    segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

/// Format each segment as `[HH:MM:SS] text`, one per line.
pub fn format_timestamped(segments: &[TranscriptLine]) -> String {
    segments
        .iter()
        .map(|s| format!("[{}] {}", format_timestamp(s.start_seconds), s.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Format segments as standard SRT (SubRip) subtitles.
pub fn format_srt(segments: &[TranscriptLine]) -> String {
    segments
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let start = format_srt_timestamp(s.start_seconds);
            let end = format_srt_timestamp(s.start_seconds + s.duration_seconds);
            format!("{}\n{} --> {}\n{}", i + 1, start, end, s.text)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Format segments as a pretty-printed JSON array.
pub fn format_json(segments: &[TranscriptLine]) -> String {
    let arr: Vec<serde_json::Value> = segments
        .iter()
        .map(|s| {
            json!({
                "start": s.start_seconds,
                "duration": s.duration_seconds,
                "text": s.text,
            })
        })
        .collect();
    serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_segments() -> Vec<TranscriptLine> {
        vec![
            TranscriptLine {
                text: "This is the first segment.".to_string(),
                start_seconds: 5.0,
                duration_seconds: 7.0,
            },
            TranscriptLine {
                text: "This is the second segment.".to_string(),
                start_seconds: 12.0,
                duration_seconds: 7.0,
            },
            TranscriptLine {
                text: "This is the third segment.".to_string(),
                start_seconds: 63.0,
                duration_seconds: 7.0,
            },
        ]
    }

    // --- format_timestamp tests ---

    #[test]
    fn timestamp_zero() {
        assert_eq!(format_timestamp(0.0), "00:00:00");
    }

    #[test]
    fn timestamp_seconds_only() {
        assert_eq!(format_timestamp(5.0), "00:00:05");
    }

    #[test]
    fn timestamp_minutes_and_seconds() {
        assert_eq!(format_timestamp(63.0), "00:01:03");
    }

    #[test]
    fn timestamp_over_one_hour() {
        assert_eq!(format_timestamp(3661.0), "01:01:01");
    }

    #[test]
    fn timestamp_fractional_seconds_truncated() {
        assert_eq!(format_timestamp(5.999), "00:00:05");
    }

    #[test]
    fn timestamp_large_value() {
        assert_eq!(format_timestamp(86399.0), "23:59:59");
    }

    // --- format_srt_timestamp tests ---

    #[test]
    fn srt_timestamp_zero() {
        assert_eq!(format_srt_timestamp(0.0), "00:00:00,000");
    }

    #[test]
    fn srt_timestamp_with_millis() {
        assert_eq!(format_srt_timestamp(5.123), "00:00:05,123");
    }

    #[test]
    fn srt_timestamp_over_one_hour() {
        assert_eq!(format_srt_timestamp(3661.5), "01:01:01,500");
    }

    // --- merge_segments tests ---

    #[test]
    fn merge_concatenates_with_spaces() {
        let segments = sample_segments();
        let result = merge_segments(&segments);
        assert_eq!(
            result,
            "This is the first segment. This is the second segment. This is the third segment."
        );
    }

    #[test]
    fn merge_empty_segments() {
        let result = merge_segments(&[]);
        assert_eq!(result, "");
    }

    #[test]
    fn merge_single_segment() {
        let segments = vec![TranscriptLine {
            text: "Hello world.".to_string(),
            start_seconds: 0.0,
            duration_seconds: 3.0,
        }];
        assert_eq!(merge_segments(&segments), "Hello world.");
    }

    // --- format_timestamped tests ---

    #[test]
    fn timestamped_format() {
        let segments = sample_segments();
        let result = format_timestamped(&segments);
        let expected = "\
[00:00:05] This is the first segment.
[00:00:12] This is the second segment.
[00:01:03] This is the third segment.";
        assert_eq!(result, expected);
    }

    #[test]
    fn timestamped_empty() {
        assert_eq!(format_timestamped(&[]), "");
    }

    // --- format_srt tests ---

    #[test]
    fn srt_format() {
        let segments = sample_segments();
        let result = format_srt(&segments);
        let expected = "\
1
00:00:05,000 --> 00:00:12,000
This is the first segment.

2
00:00:12,000 --> 00:00:19,000
This is the second segment.

3
00:01:03,000 --> 00:01:10,000
This is the third segment.";
        assert_eq!(result, expected);
    }

    #[test]
    fn srt_empty() {
        assert_eq!(format_srt(&[]), "");
    }

    #[test]
    fn srt_single_segment() {
        let segments = vec![TranscriptLine {
            text: "Only one.".to_string(),
            start_seconds: 0.5,
            duration_seconds: 2.5,
        }];
        let result = format_srt(&segments);
        assert_eq!(result, "1\n00:00:00,500 --> 00:00:03,000\nOnly one.");
    }

    // --- format_json tests ---

    #[test]
    fn json_format() {
        let segments = sample_segments();
        let result = format_json(&segments);
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0]["start"], 5.0);
        assert_eq!(parsed[0]["duration"], 7.0);
        assert_eq!(parsed[0]["text"], "This is the first segment.");
        assert_eq!(parsed[2]["start"], 63.0);
    }

    #[test]
    fn json_empty() {
        let result = format_json(&[]);
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed.len(), 0);
    }

    #[test]
    fn json_preserves_float_precision() {
        let segments = vec![TranscriptLine {
            text: "Test.".to_string(),
            start_seconds: 1.234,
            duration_seconds: 5.678,
        }];
        let result = format_json(&segments);
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed[0]["start"], 1.234);
        assert_eq!(parsed[0]["duration"], 5.678);
    }
}
