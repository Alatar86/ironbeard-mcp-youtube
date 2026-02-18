use base64::{engine::general_purpose::STANDARD, Engine};

/// Encode a varint (variable-length integer) into the buffer.
fn encode_varint(buf: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            buf.push(byte);
            break;
        } else {
            buf.push(byte | 0x80);
        }
    }
}

/// Encode a length-delimited field (wire type 2) into the buffer.
fn encode_length_delimited(buf: &mut Vec<u8>, field_number: u32, data: &[u8]) {
    let tag = ((field_number as u64) << 3) | 2;
    encode_varint(buf, tag);
    encode_varint(buf, data.len() as u64);
    buf.extend_from_slice(data);
}

/// Build the inner language params protobuf.
///
/// ```protobuf
/// message LanguageParams {
///   string sub_type = 1;       // "asr" for auto-generated
///   string language_code = 2;  // e.g. "en"
///   string sub_variant = 3;    // usually empty
/// }
/// ```
fn build_lang_params(language_code: &str) -> Vec<u8> {
    let mut buf = Vec::new();
    encode_length_delimited(&mut buf, 1, b"asr");
    encode_length_delimited(&mut buf, 2, language_code.as_bytes());
    encode_length_delimited(&mut buf, 3, b"");
    buf
}

/// Build the URL-encoded, base64-encoded protobuf params for get_transcript.
///
/// The innertube API uses multi-layer encoding:
/// 1. Inner language params protobuf → base64 → URL-encode → store as string in outer protobuf
/// 2. Outer protobuf (video_id + encoded lang string) → base64 → URL-encode
pub fn build_transcript_params(video_id: &str, language_code: &str) -> String {
    let mut buf = Vec::new();

    // Field 1: video_id
    encode_length_delimited(&mut buf, 1, video_id.as_bytes());

    // Field 2: encoded language params
    // Inner protobuf → base64 → URL-encode → embed as string field in outer protobuf
    let lang_proto = build_lang_params(language_code);
    let lang_b64 = STANDARD.encode(&lang_proto);
    let lang_url_encoded = urlencoding::encode(&lang_b64);
    encode_length_delimited(&mut buf, 2, lang_url_encoded.as_bytes());

    // Outer protobuf → base64 → URL-encode (YouTube expects URL-encoded base64 in JSON)
    let params_b64 = STANDARD.encode(&buf);
    urlencoding::encode(&params_b64).to_string()
}

/// Build params for fetching the default transcript (no language specified).
pub fn build_transcript_params_default(video_id: &str) -> String {
    let mut buf = Vec::new();
    encode_length_delimited(&mut buf, 1, video_id.as_bytes());
    let params_b64 = STANDARD.encode(&buf);
    urlencoding::encode(&params_b64).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_single_byte() {
        let mut buf = Vec::new();
        encode_varint(&mut buf, 1);
        assert_eq!(buf, vec![0x01]);
    }

    #[test]
    fn varint_multi_byte() {
        let mut buf = Vec::new();
        encode_varint(&mut buf, 300);
        assert_eq!(buf, vec![0xAC, 0x02]);
    }

    #[test]
    fn build_params_outer_structure() {
        let params = build_transcript_params("dQw4w9WgXcQ", "en");
        // URL-decode then base64-decode the outer layer
        let url_decoded = urlencoding::decode(&params).unwrap();
        let outer_bytes = STANDARD.decode(url_decoded.as_bytes()).unwrap();
        // First byte: tag for field 1 (0x0a)
        assert_eq!(outer_bytes[0], 0x0a);
        // Second byte: length of video_id (11)
        assert_eq!(outer_bytes[1], 11);
        // Video ID bytes
        assert_eq!(&outer_bytes[2..13], b"dQw4w9WgXcQ");
        // Next: tag for field 2 (0x12)
        assert_eq!(outer_bytes[13], 0x12);
    }

    #[test]
    fn build_params_deterministic() {
        let a = build_transcript_params("dQw4w9WgXcQ", "en");
        let b = build_transcript_params("dQw4w9WgXcQ", "en");
        assert_eq!(a, b);
    }

    #[test]
    fn build_default_params_video_id_only() {
        let params = build_transcript_params_default("dQw4w9WgXcQ");
        let url_decoded = urlencoding::decode(&params).unwrap();
        let outer_bytes = STANDARD.decode(url_decoded.as_bytes()).unwrap();
        assert_eq!(outer_bytes.len(), 13);
        assert_eq!(outer_bytes[0], 0x0a);
        assert_eq!(outer_bytes[1], 11);
        assert_eq!(&outer_bytes[2..13], b"dQw4w9WgXcQ");
    }
}
