use ironbeard_mcp_youtube::youtube::{self, YouTubeClient, YouTubeError};

#[tokio::test]
async fn test_fetch_real_transcript() {
    let client = YouTubeClient::new().expect("Failed to create client");

    let result = youtube::get_transcript(&client, "dQw4w9WgXcQ", Some("en")).await;

    match &result {
        Ok(transcript) => {
            println!("Title: {}", transcript.metadata.title);
            println!("Author: {}", transcript.metadata.author);
            println!("Duration: {}s", transcript.metadata.duration_seconds);
            println!(
                "Language: {} (fallback: {})",
                transcript.language, transcript.language_was_fallback
            );
            println!("Lines: {}", transcript.lines.len());

            assert!(!transcript.lines.is_empty(), "Should have transcript lines");
            assert!(!transcript.metadata.title.is_empty(), "Should have title");
            assert!(!transcript.metadata.author.is_empty(), "Should have author");
            assert!(
                transcript.metadata.duration_seconds > 0,
                "Should have duration"
            );
            assert!(
                !transcript.language_was_fallback,
                "Should not be a fallback"
            );
        }
        Err(e) => {
            panic!("Failed to fetch transcript: {}", e);
        }
    }
}

#[tokio::test]
async fn test_language_fallback() {
    let client = YouTubeClient::new().expect("Failed to create client");

    // Request a language that doesn't exist
    let result = youtube::get_transcript(&client, "dQw4w9WgXcQ", Some("xx-FAKE")).await;

    match &result {
        Ok(transcript) => {
            println!("Fallback language: {}", transcript.language);
            assert!(
                transcript.language_was_fallback,
                "Should be a fallback language"
            );
            assert!(!transcript.lines.is_empty(), "Should still have lines");
        }
        Err(e) => {
            panic!("Fallback should succeed: {}", e);
        }
    }
}

#[tokio::test]
async fn test_default_language() {
    let client = YouTubeClient::new().expect("Failed to create client");

    // No language specified — should use default
    let result = youtube::get_transcript(&client, "dQw4w9WgXcQ", None).await;

    match &result {
        Ok(transcript) => {
            println!("Default language: {}", transcript.language);
            assert!(!transcript.language_was_fallback);
            assert!(!transcript.lines.is_empty());
        }
        Err(e) => {
            panic!("Default language should succeed: {}", e);
        }
    }
}

#[tokio::test]
async fn test_invalid_video_id_error() {
    let client = YouTubeClient::new().expect("Failed to create client");

    // Use a validly-formatted but non-existent video ID
    let result = youtube::get_transcript(&client, "XXXXXXXXXXX", None).await;

    assert!(result.is_err(), "Non-existent video should return error");
    let err = result.unwrap_err();
    println!("Error for invalid video: {}", err);

    // Should be a parse error or video not found (YouTube returns playability errors)
    assert!(
        matches!(
            err,
            YouTubeError::VideoNotFound(_) | YouTubeError::ParseError(_)
        ),
        "Expected VideoNotFound or ParseError, got: {}",
        err
    );
}

#[tokio::test]
async fn test_video_id_parsing_rejects_garbage() {
    let result = youtube::parse_video_id("not-a-valid-url-at-all");
    assert!(result.is_err());
    assert!(matches!(
        result.unwrap_err(),
        YouTubeError::InvalidVideoId(_)
    ));
}

#[tokio::test]
async fn test_service_plain_format() {
    use ironbeard_mcp_youtube::{OutputFormat, TranscriptService};

    let service = TranscriptService::new().expect("Failed to create service");
    let result = service
        .get_transcript("dQw4w9WgXcQ", Some("en"), OutputFormat::Plain)
        .await;

    match result {
        Ok(transcript) => {
            let text = &transcript.formatted_text;
            assert!(!text.is_empty(), "Plain text should not be empty");
            // Plain text should NOT contain timestamp markers
            assert!(
                !text.contains("[00:"),
                "Plain text should not have timestamps"
            );
        }
        Err(e) => panic!("Service plain format failed: {}", e),
    }
}

#[tokio::test]
async fn test_service_srt_format() {
    use ironbeard_mcp_youtube::{OutputFormat, TranscriptService};

    let service = TranscriptService::new().expect("Failed to create service");
    let result = service
        .get_transcript("dQw4w9WgXcQ", Some("en"), OutputFormat::Srt)
        .await;

    match result {
        Ok(transcript) => {
            let text = &transcript.formatted_text;
            assert!(!text.is_empty(), "SRT should not be empty");
            // SRT should have sequence numbers and timestamp arrows
            assert!(text.contains("1\n"), "SRT should start with sequence 1");
            assert!(text.contains(" --> "), "SRT should have timestamp arrows");
        }
        Err(e) => panic!("Service SRT format failed: {}", e),
    }
}
