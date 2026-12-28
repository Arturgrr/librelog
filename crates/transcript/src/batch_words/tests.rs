use serde_json::json;

use super::*;

fn response(value: Value) -> batch::Response {
    serde_json::from_value(value).unwrap()
}

/// Written by the TypeScript this replaced, from random responses and updates.
#[test]
fn words_come_out_as_stored_transcripts_have_them() {
    let vectors = std::env::var("BATCH_WORDS_VECTORS").map_or_else(
        |_| include_str!("vectors.jsonl").to_owned(),
        |path| std::fs::read_to_string(path).unwrap(),
    );
    for (line, vector) in vectors.lines().enumerate() {
        let vector: Value = serde_json::from_str(vector).unwrap();
        let expected: Vec<BatchTranscriptWord> =
            serde_json::from_value(vector["words"].clone()).unwrap();
        let words = if vector["segment"].is_object() {
            batch_segment(&serde_json::from_value(vector["segment"].clone()).unwrap())
                .map(|segment| segment.words)
                .unwrap_or_default()
        } else {
            batch_response_words(&response(vector["response"].clone()))
        };
        assert_eq!(words, expected, "line {}", line + 1);
        assert_eq!(serde_json::to_value(&words).unwrap(), vector["words"]);
    }
}
