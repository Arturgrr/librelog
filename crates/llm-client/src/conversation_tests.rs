use anlg_pii::Kind;
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::tests::Server;
use crate::*;

const CARD: &str = "4111 1111 1111 1111";

fn user(text: &str) -> Message {
    Message::User {
        text: text.into(),
        images: Vec::new(),
        audio: None,
    }
}

fn call(id: &str, input: Value, kept: Value) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "find".into(),
        input,
        kept,
    }
}

/// A question, a thought, a call and what it found.
fn looked_up(thought: Value, call_kept: Value) -> Conversation {
    Conversation {
        system: "Be short.".into(),
        messages: vec![
            user("Where is Ana?"),
            Message::Assistant(vec![
                Said::Thought {
                    text: "Hm.".into(),
                    kept: thought,
                },
                Said::Text("Looking.".into()),
                Said::Call(call("c1", json!({"q": "Ana"}), call_kept)),
            ]),
            Message::Tools(vec![ToolResult {
                id: "c1".into(),
                name: "find".into(),
                output: json!({"found": 1}),
                failed: false,
            }]),
        ],
        tools: vec![Tool {
            name: "find".into(),
            description: "Finds.".into(),
            input: json!({
                "type": "object",
                "properties": {
                    "q": {"type": ["string", "null"], "maxLength": 9},
                    "how": {"type": "string", "enum": ["a", "b"]},
                },
                "required": ["q"],
                "additionalProperties": false,
            }),
        }],
        ..Conversation::default()
    }
}

async fn turns(model: &Model, conversation: Conversation) -> Vec<Turn> {
    converse(&reqwest::Client::new(), model, conversation)
        .map(|turn| turn.unwrap())
        .filter(|turn| std::future::ready(*turn != Turn::Waiting))
        .collect()
        .await
}

#[tokio::test]
async fn anthropic_calls_tools_and_gets_its_signed_thoughts_back() {
    let server = Server::streaming(&[
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "Look"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "s2"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t1", "name": "find", "input": {}}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"q\":"}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "\"Bia\"}"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "message_stop"}),
    ])
    .await;
    let model = server.model(Protocol::Anthropic, "anthropic", "claude-sonnet-4-6");
    let conversation = looked_up(json!({"anthropic": {"signature": "s1"}}), Value::Null);
    let got = turns(&model, conversation).await;

    assert_eq!(
        got,
        [
            Turn::Thought("Look".into()),
            Turn::ThoughtOver(json!({"anthropic": {"signature": "s2"}})),
            Turn::Call(call("t1", json!({"q": "Bia"}), Value::Null)),
        ]
    );
    let body = server.only_request().body;
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "Where is Ana?"}]},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "Hm.", "signature": "s1"},
                {"type": "text", "text": "Looking."},
                {"type": "tool_use", "id": "c1", "name": "find", "input": {"q": "Ana"}},
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "{\"found\":1}", "is_error": false},
            ]},
        ])
    );
    assert_eq!(body["tools"][0]["input_schema"]["required"], json!(["q"]));
    assert!(body["tool_choice"].is_null());
}

#[tokio::test]
async fn chat_completions_send_calls_in_pieces() {
    let piece = |call: Value| json!({"choices": [{"delta": {"tool_calls": [call]}}]});
    let server = Server::streaming(&[
        json!({"choices": [{"delta": {"reasoning_content": "Hm"}}]}),
        piece(json!({"index": 0, "id": "a", "function": {"name": "find", "arguments": ""}})),
        piece(json!({"index": 0, "function": {"arguments": "{\"q\":1"}})),
        piece(json!({"index": 1, "id": "b", "function": {"name": "find", "arguments": "{not"}})),
        piece(json!({"index": 0, "function": {"arguments": "}"}})),
        json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
    ])
    .await;
    let field = json!({"openaiCompatible": {"field": "reasoning_content"}});
    let mut conversation = looked_up(field.clone(), Value::Null);
    conversation.only_text = true;
    let got = turns(&server.chat(), conversation).await;

    assert_eq!(
        got,
        [
            Turn::Thought("Hm".into()),
            Turn::ThoughtOver(field),
            Turn::Call(call("a", json!({"q": 1}), Value::Null)),
            Turn::Call(call("b", json!("{not"), Value::Null)),
        ]
    );
    let body = server.only_request().body;
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "Be short."},
            {"role": "user", "content": "Where is Ana?"},
            {
                "role": "assistant",
                "content": "Looking.",
                "reasoning_content": "Hm.",
                "tool_calls": [{"id": "c1", "type": "function", "function": {
                    "name": "find", "arguments": "{\"q\":\"Ana\"}",
                }}],
            },
            {"role": "tool", "tool_call_id": "c1", "content": "{\"found\":1}"},
        ])
    );
    assert_eq!(body["tools"][0]["function"]["name"], "find");
    assert_eq!(body["tool_choice"], "none");
}

#[tokio::test]
async fn openai_gets_its_sealed_thoughts_back() {
    let server = Server::streaming(&[
        json!({"type": "response.output_item.done", "item": {
            "type": "reasoning", "id": "r2", "encrypted_content": "sealed2",
        }}),
        json!({"type": "response.output_item.done", "item": {
            "type": "function_call", "call_id": "d", "name": "find", "arguments": "{}",
        }}),
        json!({"type": "response.completed"}),
    ])
    .await;
    let model = server.model(Protocol::OpenAiResponses, "openai", "gpt-5.2");
    let kept = json!({"openai": {"itemId": "r1", "reasoningEncryptedContent": "sealed"}});
    let got = turns(&model, looked_up(kept, Value::Null)).await;

    let kept = json!({"openai": {"itemId": "r2", "reasoningEncryptedContent": "sealed2"}});
    assert_eq!(
        got,
        [
            Turn::ThoughtOver(kept),
            Turn::Call(call("d", json!({}), Value::Null)),
        ]
    );
    let body = server.only_request().body;
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(
        body["input"].as_array().unwrap()[2..],
        [
            json!({"type": "reasoning", "id": "r1", "summary": [], "encrypted_content": "sealed"}),
            json!({"role": "assistant", "content": [{"type": "output_text", "text": "Looking."}]}),
            json!({"type": "function_call", "call_id": "c1", "name": "find", "arguments": "{\"q\":\"Ana\"}"}),
            json!({"type": "function_call_output", "call_id": "c1", "output": "{\"found\":1}"}),
        ]
    );
}

#[tokio::test]
async fn gemini_gets_its_signatures_back_and_only_the_schema_it_knows() {
    let server = Server::streaming(&[json!({"candidates": [{"content": {"parts": [
        {"thought": true, "text": "Hm"},
        {"functionCall": {"name": "find", "args": {"q": "Bia"}}, "thoughtSignature": "g2"},
    ]}}]})])
    .await;
    let model = server.model(Protocol::Google, "google_generative_ai", "gemini-3-pro");
    let kept = json!({"google": {"thoughtSignature": "g1"}});
    let got = turns(&model, looked_up(Value::Null, kept)).await;

    assert_eq!(got[0], Turn::Thought("Hm".into()));
    let Turn::Call(call) = &got[1] else {
        panic!("{got:?}");
    };
    assert!(!call.id.is_empty());
    assert_eq!(call.kept, json!({"google": {"thoughtSignature": "g2"}}));
    let body = server.only_request().body;
    assert_eq!(
        body["contents"].as_array().unwrap()[1..],
        [
            json!({"role": "model", "parts": [
                {"text": "Looking."},
                {"functionCall": {"name": "find", "args": {"q": "Ana"}}, "thoughtSignature": "g1"},
            ]}),
            json!({"role": "user", "parts": [
                {"functionResponse": {"name": "find", "response": {"output": {"found": 1}}}},
            ]}),
        ]
    );
    assert_eq!(
        body["tools"][0]["functionDeclarations"][0]["parameters"],
        json!({
            "type": "object",
            "properties": {
                "q": {"type": "string", "nullable": true},
                "how": {"type": "string", "enum": ["a", "b"]},
            },
            "required": ["q"],
        })
    );
}

#[tokio::test]
async fn private_values_are_hidden_in_every_part_of_a_conversation() {
    let server = Server::streaming(&[
        json!({"choices": [{"delta": {"reasoning_content": "It is [CARD"}}]}),
        json!({"choices": [{"delta": {"reasoning_content": " 1]"}}]}),
        json!({"choices": [{"delta": {"content": "Paid with [CA"}}]}),
        json!({"choices": [{"delta": {"content": "RD 1]"}}]}),
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "a", "function": {
            "name": "find", "arguments": "{\"q\":\"[CARD 1]\"}",
        }}]}}]}),
    ])
    .await;
    let field = json!({"openaiCompatible": {"field": "reasoning_content"}});
    let mut conversation = looked_up(field.clone(), Value::Null);
    conversation.system = format!("system {CARD}");
    conversation.messages = vec![
        user(&format!("card {CARD}")),
        Message::Assistant(vec![
            Said::Thought {
                text: format!("thought {CARD}"),
                kept: field.clone(),
            },
            Said::Text(format!("text {CARD}")),
            Said::Call(call("0", json!({"q": {"deep": [CARD]}}), Value::Null)),
        ]),
        Message::Tools(vec![ToolResult {
            id: "0".into(),
            name: "find".into(),
            output: json!({"found": [CARD], "text": format!("{{\"card\":\"{CARD}\"}}")}),
            failed: false,
        }]),
    ];
    let model = Model {
        hidden: vec![Kind::Cards],
        ..server.chat()
    };
    let got = turns(&model, conversation).await;

    let sent = server.only_request().body.to_string();
    assert!(!sent.contains("4111"), "{sent}");
    assert_eq!(sent.matches("[CARD 1]").count(), 8, "{sent}");
    let said = |pick: fn(&Turn) -> Option<&String>| -> String {
        got.iter().filter_map(pick).cloned().collect()
    };
    let text = said(|turn| match turn {
        Turn::Text(text) => Some(text),
        _ => None,
    });
    let thought = said(|turn| match turn {
        Turn::Thought(text) => Some(text),
        _ => None,
    });
    assert_eq!(text, format!("Paid with {CARD}"));
    assert_eq!(thought, format!("It is {CARD}"));
    assert_eq!(
        got.last(),
        Some(&Turn::Call(call("a", json!({"q": CARD}), Value::Null)))
    );
}

#[tokio::test]
async fn thoughts_between_tags_are_told_apart() {
    let texts = ["<thi", "nk>Hm", " so</th", "ink>Yes"];
    let events = texts.map(|text| json!({"choices": [{"delta": {"content": text}}]}));
    let server = Server::streaming(&events).await;
    let conversation = Conversation {
        messages: vec![user("?")],
        ..Conversation::default()
    };
    let got = turns(&server.chat(), conversation).await;
    let mut thought = String::new();
    let mut text = String::new();
    for turn in got {
        match turn {
            Turn::Thought(more) => thought.push_str(&more),
            Turn::Text(more) => text.push_str(&more),
            turn => panic!("{turn:?}"),
        }
    }
    assert_eq!((thought.as_str(), text.as_str()), ("Hm so", "Yes"));
}
