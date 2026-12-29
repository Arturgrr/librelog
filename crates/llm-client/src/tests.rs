use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::*;

pub struct Received {
    pub head: String,
    pub body: Value,
}

impl Received {
    fn path(&self) -> &str {
        self.head.split(' ').nth(1).unwrap()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            found.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

pub struct Server {
    url: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    /// Answers each request with the next response: its status line and headers, then the pieces
    /// of its body, written one at a time.
    async fn new(responses: Vec<(&'static str, Vec<Vec<u8>>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&received);
        tokio::spawn(async move {
            for (head, pieces) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let request = read_request(&mut stream).await;
                seen.lock().unwrap().push(request);
                let head = format!("HTTP/1.1 {head}\r\nconnection: close\r\n\r\n");
                stream.write_all(head.as_bytes()).await.unwrap();
                for piece in pieces {
                    if stream.write_all(&piece).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                stream.shutdown().await.ok();
            }
        });
        Self { url, received }
    }

    pub async fn streaming(events: &[Value]) -> Self {
        Self::new(vec![("200 OK", sse(events))]).await
    }

    fn requests(&self) -> usize {
        self.received.lock().unwrap().len()
    }

    pub fn only_request(&self) -> Received {
        assert_eq!(self.requests(), 1);
        self.received.lock().unwrap().remove(0)
    }

    pub fn model(&self, protocol: Protocol, provider: &str, model: &str) -> Model {
        Model {
            protocol,
            provider: provider.into(),
            model: model.into(),
            address: format!("{}/v1", self.url),
            key: "sk-secret".into(),
            effort: None,
            hidden: Vec::new(),
            through: None,
        }
    }

    pub fn chat(&self) -> Model {
        self.model(Protocol::OpenAiChat, "custom", "some-model")
    }
}

async fn read_request(stream: &mut TcpStream) -> Received {
    let mut request = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = stream.read(&mut buffer).await.unwrap();
        request.extend_from_slice(&buffer[..read]);
        let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
            continue;
        };
        let mut received = Received {
            head: String::from_utf8_lossy(&request[..end]).into_owned(),
            body: Value::Null,
        };
        let length: usize = received.header("content-length").unwrap().parse().unwrap();
        while request.len() < end + 4 + length {
            let read = stream.read(&mut buffer).await.unwrap();
            request.extend_from_slice(&buffer[..read]);
        }
        received.body = serde_json::from_slice(&request[end + 4..]).unwrap();
        return received;
    }
}

fn sse(events: &[Value]) -> Vec<Vec<u8>> {
    events
        .iter()
        .map(|event| format!("data: {event}\n\n").into_bytes())
        .collect()
}

fn chat_text(text: &str) -> Value {
    json!({"choices": [{"delta": {"content": text}}]})
}

fn chat_texts(texts: &[&str]) -> Vec<Value> {
    texts.iter().map(|text| chat_text(text)).collect()
}

fn request() -> Request {
    Request {
        system: "Be brief.".into(),
        prompt: "Summarize.".into(),
        ..Request::default()
    }
}

fn detailed_request() -> Request {
    Request {
        images: vec![Image {
            media_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        }],
        max_tokens: Some(100),
        temperature: Some(0.5),
        top_p: Some(0.9),
        ..request()
    }
}

async fn events(model: &Model, request: Request) -> Vec<Result<Event, Error>> {
    ask(&reqwest::Client::new(), model, request).collect().await
}

async fn answer(model: &Model, request: Request) -> Result<String, Error> {
    crate::answer(&reqwest::Client::new(), model, request).await
}

fn text(text: &str) -> Result<Event, Error> {
    Ok(Event::Text(text.into()))
}

const THINKING: Result<Event, Error> = Ok(Event::Thinking);

#[tokio::test]
async fn anthropic_is_asked_in_its_own_words_and_its_thoughts_are_not_text() {
    let server = Server::streaming(&[
        json!({"type": "message_start", "message": {}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "Hmm"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Hi "}}),
        json!({"type": "ping"}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "there"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
        json!({"type": "message_stop"}),
    ])
    .await;
    let model = Model {
        effort: Some(Effort::Low),
        ..server.model(Protocol::Anthropic, "anthropic", "claude-opus-4-1")
    };
    let request = Request {
        max_tokens: None,
        ..detailed_request()
    };

    assert_eq!(
        events(&model, request).await,
        [THINKING, THINKING, text("Hi "), THINKING, text("there")]
    );
    let sent = server.only_request();
    assert_eq!(sent.path(), "/v1/messages");
    assert_eq!(sent.header("x-api-key"), Some("sk-secret"));
    assert_eq!(sent.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(sent.header("authorization"), None);
    assert_eq!(
        sent.body,
        json!({
            "model": "claude-opus-4-1",
            "max_tokens": 32_000,
            "thinking": {"type": "adaptive"},
            "output_config": {"effort": "low"},
            "system": [{"type": "text", "text": "Be brief."}],
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "Summarize."},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQID"}},
            ]}],
            "stream": true,
        })
    );
}

#[tokio::test]
async fn an_anthropic_model_not_known_here_may_write_the_default_length() {
    let server = Server::streaming(&[]).await;
    let model = server.model(Protocol::Anthropic, "anthropic", "claude-of-the-future");
    let request = Request {
        max_tokens: None,
        ..detailed_request()
    };
    let _ = events(&model, request).await;
    let body = server.received.lock().unwrap()[0].body.clone();
    assert_eq!(body["max_tokens"], 64_000);
    assert_eq!(body["temperature"], 0.5);
    assert_eq!(body["top_p"], Value::Null);
}

#[tokio::test]
async fn a_compatible_server_streams_chat_completions() {
    let mut pieces = sse(&[
        json!({"choices": [{"delta": {"role": "assistant", "content": ""}}]}),
        json!({"choices": [{"delta": {"reasoning_content": "Hmm"}}]}),
        chat_text("Hi"),
        json!({"choices": [], "usage": {"total_tokens": 3}}),
    ]);
    pieces.insert(0, b": waiting\r\n\r\n".to_vec());
    pieces.push(b"data: [DONE]\n\n".to_vec());
    let server = Server::new(vec![("200 OK", pieces)]).await;
    let model = Model {
        effort: Some(Effort::High),
        ..server.chat()
    };

    assert_eq!(
        events(&model, detailed_request()).await,
        [THINKING, text("Hi")]
    );
    let sent = server.only_request();
    assert_eq!(sent.path(), "/v1/chat/completions");
    assert_eq!(sent.header("authorization"), Some("Bearer sk-secret"));
    assert_eq!(sent.header("origin"), None);
    assert_eq!(
        sent.body,
        json!({
            "model": "some-model",
            "messages": [
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": [
                    {"type": "text", "text": "Summarize."},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQID"}},
                ]},
            ],
            "max_tokens": 100,
            "temperature": 0.5,
            "top_p": 0.9,
            "reasoning_effort": "high",
            "stream": true,
        })
    );
}

#[tokio::test]
async fn providers_of_chat_completions_get_the_headers_and_fields_they_want() {
    let ask_as = async |provider: &str, key: &str| {
        let server = Server::streaming(&chat_texts(&["Hi"])).await;
        let model = Model {
            key: key.into(),
            effort: Some(Effort::Medium),
            ..server.model(Protocol::OpenAiChat, provider, "a-model")
        };
        assert_eq!(answer(&model, request()).await.unwrap(), "Hi");
        (server.only_request(), server.url)
    };

    let (sent, _) = ask_as("openrouter", "sk-secret").await;
    assert_eq!(sent.header("x-openrouter-title"), Some("Librelog"));
    assert!(sent.header("http-referer").is_some());
    assert!(sent.header("x-openrouter-categories").is_some());
    assert_eq!(sent.body["reasoning"], json!({"effort": "medium"}));
    assert_eq!(sent.body["reasoning_effort"], Value::Null);

    let (sent, url) = ask_as("ollama", "").await;
    assert_eq!(sent.header("origin"), Some(url.as_str()));
    assert_eq!(sent.header("authorization"), None);

    let (sent, _) = ask_as("azure_ai", "sk-secret").await;
    assert_eq!(sent.header("api-key"), Some("sk-secret"));
    assert_eq!(sent.header("authorization"), Some("Bearer sk-secret"));

    let (sent, _) = ask_as("builtin", "sk-secret").await;
    assert_eq!(sent.body["reasoning_effort"], Value::Null);
}

#[tokio::test]
async fn an_openai_model_that_reasons_gets_no_temperature() {
    let server = Server::streaming(&[
        json!({"type": "response.created", "response": {"error": null}}),
        json!({"type": "response.output_item.added", "item": {"type": "reasoning"}}),
        json!({"type": "response.output_text.delta", "delta": "Hi"}),
        json!({"type": "response.completed", "response": {"output": []}}),
    ])
    .await;
    let model = Model {
        effort: Some(Effort::High),
        ..server.model(Protocol::OpenAiResponses, "openai", "gpt-5.2")
    };

    assert_eq!(
        events(&model, detailed_request()).await,
        [THINKING, text("Hi")]
    );
    let sent = server.only_request();
    assert_eq!(sent.path(), "/v1/responses");
    assert_eq!(sent.header("authorization"), Some("Bearer sk-secret"));
    assert_eq!(
        sent.body,
        json!({
            "model": "gpt-5.2",
            "input": [
                {"role": "developer", "content": "Be brief."},
                {"role": "user", "content": [
                    {"type": "input_text", "text": "Summarize."},
                    {"type": "input_image", "image_url": "data:image/png;base64,AQID"},
                ]},
            ],
            "max_output_tokens": 100,
            "reasoning": {"effort": "high"},
            "stream": true,
        })
    );
}

#[tokio::test]
async fn azure_openai_is_found_from_the_address_of_the_resource() {
    for path in ["", "/", "/openai", "/openai/v1/"] {
        let server = Server::streaming(&[
            json!({"type": "response.output_text.delta", "delta": "Hi"}),
            json!({"type": "response.completed"}),
        ])
        .await;
        let model = Model {
            address: format!("{}{path}", server.url),
            effort: Some(Effort::High),
            ..server.model(Protocol::OpenAiResponses, "azure_openai", "gpt-4.1")
        };
        assert_eq!(answer(&model, detailed_request()).await.unwrap(), "Hi");
        let sent = server.only_request();
        assert_eq!(sent.path(), "/openai/v1/responses?api-version=v1");
        assert_eq!(sent.header("api-key"), Some("sk-secret"));
        assert_eq!(sent.header("authorization"), None);
        assert_eq!(sent.body["temperature"], 0.5);
        assert_eq!(sent.body["reasoning"], Value::Null);
        assert_eq!(sent.body["input"][0]["role"], "system");
    }
}

#[tokio::test]
async fn google_is_asked_with_the_id_of_a_model_or_its_whole_name() {
    for name in ["gemini-2.5-flash", "models/gemini-2.5-flash"] {
        let server = Server::streaming(&[
            json!({"candidates": [{"content": {"parts": [{"text": "Hmm", "thought": true}]}}]}),
            json!({"candidates": [{"content": {"parts": [{"text": "Hi"}]}, "finishReason": "STOP"}]}),
            json!({"usageMetadata": {}}),
        ])
        .await;
        let model = Model {
            effort: Some(Effort::Low),
            ..server.model(Protocol::Google, "google_generative_ai", name)
        };
        assert_eq!(
            events(&model, detailed_request()).await,
            [THINKING, text("Hi")]
        );
        let sent = server.only_request();
        assert_eq!(
            sent.path(),
            "/v1/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
        assert_eq!(sent.header("x-goog-api-key"), Some("sk-secret"));
        assert_eq!(
            sent.body,
            json!({
                "generationConfig": {
                    "maxOutputTokens": 100,
                    "temperature": 0.5,
                    "topP": 0.9,
                    "thinkingConfig": {"thinkingBudget": 1024},
                },
                "contents": [{"role": "user", "parts": [
                    {"text": "Summarize."},
                    {"inlineData": {"mimeType": "image/png", "data": "AQID"}},
                ]}],
                "systemInstruction": {"parts": [{"text": "Be brief."}]},
            })
        );
    }
}

#[tokio::test]
async fn each_gemini_gets_the_thinking_setting_it_understands() {
    let sent_to = async |name: &str| {
        let server = Server::streaming(&[]).await;
        let model = Model {
            effort: Some(Effort::High),
            ..server.model(Protocol::Google, "google_generative_ai", name)
        };
        assert_eq!(answer(&model, request()).await, Err(Error::Empty));
        server.only_request().body
    };
    let thinking = |body: Value| body["generationConfig"]["thinkingConfig"].clone();
    assert_eq!(
        thinking(sent_to("gemini-3-pro-preview").await),
        json!({"thinkingLevel": "high"})
    );
    assert_eq!(thinking(sent_to("gemini-2.0-flash").await), Value::Null);
    let gemma = sent_to("gemma-3-27b-it").await;
    assert_eq!(gemma["systemInstruction"], Value::Null);
    assert_eq!(
        gemma["contents"][0]["parts"],
        json!([{"text": "Be brief.\n\n"}, {"text": "Summarize."}])
    );
}

#[tokio::test]
async fn an_event_split_in_the_middle_of_a_letter_is_still_read() {
    let stream = format!("data: {}\r\n\r\n", chat_text("reunião às três"));
    let pieces = stream.bytes().map(|byte| vec![byte]).collect();
    let server = Server::new(vec![("200 OK", pieces)]).await;
    assert_eq!(
        events(&server.chat(), request()).await,
        [text("reunião às três")]
    );
}

#[tokio::test]
async fn thoughts_between_tags_are_left_out_wherever_they_are_split() {
    for (pieces, expected) in [
        (vec!["<think>Hmm</think>\n\nHi"], "Hi"),
        (
            vec!["\n<thi", "nking>H", "m <b>é</th", "inking>", "\n", "Hi"],
            "Hi",
        ),
        (vec!["<think>a</think>", "<thinking>b</thinking>Hi"], "Hi"),
        (vec!["<th", "e> Hi"], "<the> Hi"),
        (vec!["Hi <think>", "no</think>"], "Hi <think>no</think>"),
        (vec!["<thi"], "<thi"),
    ] {
        let server = Server::streaming(&chat_texts(&pieces)).await;
        assert_eq!(answer(&server.chat(), request()).await.unwrap(), expected);
    }
}

#[tokio::test]
async fn an_answer_with_only_thoughts_is_empty() {
    let server = Server::streaming(&chat_texts(&["<think>Hmm", " never ends"])).await;
    assert_eq!(
        events(&server.chat(), request()).await,
        [THINKING, THINKING, Err(Error::Empty)]
    );
}

#[tokio::test]
async fn private_values_never_leave_and_come_back_in_the_answer() {
    let server = Server::streaming(&chat_texts(&[
        "Write to [EM",
        "AIL 1",
        "] or \\[email_2\\], not [EMAIL 9] [",
        "x]",
        " [EMAIL 1",
    ]))
    .await;
    let model = Model {
        hidden: vec![anlg_pii::Kind::Emails],
        ..server.chat()
    };
    let request = Request {
        system: "I am ana@example.com.".into(),
        prompt: "Ask bob@example.com and ana@example.com.".into(),
        ..Request::default()
    };

    assert_eq!(
        events(&model, request).await,
        [
            text("Write to "),
            THINKING,
            text("ana@example.com or bob@example.com, not [EMAIL 9] "),
            text("[x]"),
            text(" "),
            text("[EMAIL 1"),
        ]
    );
    let sent = server.only_request();
    let system = sent.body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("I am [EMAIL 1].\n\nPrivate values in this conversation"));
    assert_eq!(
        sent.body["messages"][1]["content"],
        "Ask [EMAIL 2] and [EMAIL 1]."
    );
}

#[tokio::test]
async fn a_request_with_nothing_private_is_sent_as_it_is() {
    let server = Server::streaming(&chat_texts(&["Hi ["])).await;
    let model = Model {
        hidden: vec![anlg_pii::Kind::Emails],
        ..server.chat()
    };
    assert_eq!(events(&model, request()).await, [text("Hi [")]);
    assert_eq!(
        server.only_request().body["messages"][0]["content"],
        "Be brief."
    );
}

#[tokio::test]
async fn a_busy_model_is_asked_again_until_it_answers() {
    let server = Server::new(vec![
        ("503 Busy", vec![]),
        ("500 Oops", vec![]),
        (
            "200 OK",
            sse(&[json!({"error": {"code": 502, "message": "Provider error"}})]),
        ),
        ("200 OK", sse(&chat_texts(&["Hi"]))),
    ])
    .await;
    assert_eq!(events(&server.chat(), request()).await, [text("Hi")]);
    assert_eq!(server.requests(), 4);
}

#[tokio::test]
async fn it_gives_up_after_four_more_tries() {
    let server = Server::new(vec![("529 Overloaded", vec![]); 6]).await;
    assert_eq!(answer(&server.chat(), request()).await, Err(Error::Busy));
    assert_eq!(server.requests(), 5);
}

#[tokio::test]
async fn it_waits_as_long_as_the_server_asks() {
    let server = Server::new(vec![
        ("429 Slow Down\r\nretry-after: 1", vec![]),
        ("200 OK", sse(&chat_texts(&["Hi"]))),
    ])
    .await;
    let start = Instant::now();
    assert_eq!(answer(&server.chat(), request()).await.unwrap(), "Hi");
    assert!(start.elapsed() >= Duration::from_secs(1));
}

#[tokio::test]
async fn an_answer_that_began_is_not_asked_for_again() {
    let server = Server::streaming(&[
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hi"}}),
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
    ])
    .await;
    let model = server.model(Protocol::Anthropic, "anthropic", "claude-opus-4-6");
    assert_eq!(
        events(&model, request()).await,
        [text("Hi"), Err(Error::Busy)]
    );
    assert_eq!(server.requests(), 1);
}

#[tokio::test]
async fn an_anthropic_answer_that_is_cut_off_is_an_error() {
    let server = Server::streaming(&[
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hi"}}),
    ])
    .await;
    let model = server.model(Protocol::Anthropic, "anthropic", "claude-opus-4-6");
    let events = events(&model, request()).await;
    assert_eq!(events[0], text("Hi"));
    assert!(matches!(&events[1], Err(Error::Unreachable(_))));
}

#[tokio::test]
async fn each_refusal_says_what_to_do_about_it() {
    let cases = [
        ("401 No", r#"{"error":{"message":"Bad key"}}"#, Error::Key),
        (
            "400 No",
            r#"{"error":{"message":"API key not valid. Please pass a valid API key."}}"#,
            Error::Key,
        ),
        (
            "429 No",
            r#"{"error":{"code":"insufficient_quota"}}"#,
            Error::Limit,
        ),
        ("402 No", "", Error::Limit),
        (
            "400 No",
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 9 tokens"}}"#,
            Error::TooLong,
        ),
        (
            "404 No",
            r#"{"error":{"message":"No such model"}}"#,
            Error::Refused {
                status: 404,
                message: "No such model".into(),
            },
        ),
        (
            "200 OK",
            r#"{"error":"something else"}"#,
            Error::Broken("something else".into()),
        ),
        (
            "200 OK",
            "data: {\"error\":{\"code\":\"context_length_exceeded\",\"message\":\"\"}}\n\n",
            Error::TooLong,
        ),
    ];
    for (status, body, expected) in cases {
        let server = Server::new(vec![(status, vec![body.as_bytes().to_vec()]); 2]).await;
        assert_eq!(answer(&server.chat(), request()).await, Err(expected));
        assert_eq!(server.requests(), 1, "{body}");
    }
}

#[tokio::test]
async fn a_built_in_model_that_ran_out_of_room_did_not_answer() {
    let cut = [json!({"choices": [{"delta": {"content": "Hi"}, "finish_reason": "length"}]})];
    for (provider, limit, expected) in [
        ("builtin", None, Err(Error::TooLong)),
        ("builtin", Some(1), Ok("Hi".to_string())),
        ("custom", None, Ok("Hi".to_string())),
    ] {
        let server = Server::streaming(&cut).await;
        let model = server.model(Protocol::OpenAiChat, provider, "tiny");
        let request = Request {
            max_tokens: limit,
            ..request()
        };
        assert_eq!(answer(&model, request).await, expected);
    }
}

#[tokio::test]
async fn a_failed_response_of_openai_is_an_error() {
    let server = Server::streaming(&[
        json!({"type": "response.output_text.delta", "delta": "Hi"}),
        json!({"type": "response.failed", "response": {"error": {"code": "server_error", "message": "Oops"}}}),
    ])
    .await;
    let model = server.model(Protocol::OpenAiResponses, "openai", "gpt-4.1");
    let refused = Error::Refused {
        status: 500,
        message: "Oops".into(),
    };
    assert_eq!(events(&model, request()).await, [text("Hi"), Err(refused)]);
}

#[tokio::test]
async fn a_server_that_is_not_running_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    for address in [address.as_str(), "not an address", ""] {
        let model = Model {
            address: address.into(),
            ..Server::new(vec![]).await.chat()
        };
        assert!(matches!(
            answer(&model, request()).await,
            Err(Error::Unreachable(_))
        ));
    }
}

#[tokio::test]
async fn a_huge_event_or_error_is_not_kept() {
    let endless = vec![vec![b'a'; 1024 * 1024]; 9];
    let server = Server::new(vec![
        ("200 OK", endless),
        ("400 No", vec![vec![b'a'; 200_000]]),
    ])
    .await;
    assert!(matches!(
        answer(&server.chat(), request()).await,
        Err(Error::Broken(_))
    ));
    let Err(Error::Refused { message, .. }) = answer(&server.chat(), request()).await else {
        panic!("a 400 is a refusal");
    };
    assert_eq!(message.len(), 500);
}

#[test]
fn a_model_is_printed_without_its_key() {
    let model = Model {
        protocol: Protocol::Google,
        provider: "google_generative_ai".into(),
        model: "gemini-3-pro".into(),
        address: String::new(),
        key: "sk-secret".into(),
        effort: Some(Effort::Low),
        hidden: Vec::new(),
        through: None,
    };
    assert!(!format!("{model:?}").contains("sk-secret"));
}

#[tokio::test]
async fn a_recording_goes_with_the_prompt() {
    let request = Request {
        audio: Some(Audio {
            media_type: "audio/mpeg".into(),
            bytes: vec![1, 2, 3],
        }),
        ..request()
    };
    let server = Server::streaming(&chat_texts(&["Hi"])).await;
    let model = server.model(Protocol::OpenAiChat, "openai", "gpt-audio");
    assert_eq!(answer(&model, request.clone()).await.unwrap(), "Hi");
    assert_eq!(
        server.only_request().body["messages"][1]["content"],
        json!([
            {"type": "text", "text": "Summarize."},
            {"type": "input_audio", "input_audio": {"data": "AQID", "format": "mp3"}},
        ])
    );

    let server = Server::streaming(&[
        json!({"candidates": [{"content": {"parts": [{"text": "Hi"}]}, "finishReason": "STOP"}]}),
    ])
    .await;
    let model = server.model(Protocol::Google, "google_generative_ai", "gemini-2.5-flash");
    assert_eq!(answer(&model, request).await.unwrap(), "Hi");
    assert_eq!(
        server.only_request().body["contents"][0]["parts"],
        json!([
            {"text": "Summarize."},
            {"inlineData": {"mimeType": "audio/mpeg", "data": "AQID"}},
        ])
    );
}

struct Account(&'static [(&'static str, &'static str)]);

impl SignIn for Account {
    fn access(&self) -> Work<Access> {
        let headers = self.0.iter().map(|(name, value)| (*name, (*value).into()));
        let access = Access {
            token: "fresh".into(),
            headers: headers.collect(),
        };
        Box::pin(async { Ok(access) })
    }
}

#[tokio::test]
async fn a_subscription_is_asked_in_its_own_way() {
    let server = Server::streaming(&[json!({
        "type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "hi"},
    }), json!({"type": "message_stop"})])
    .await;
    let model = Model {
        through: Some(Through::SignIn(Arc::new(Account(&[(
            "anthropic-beta",
            "oauth",
        )])))),
        ..server.model(Protocol::Anthropic, "claude", "claude-sonnet-5")
    };
    answer(&model, request()).await.unwrap();
    let asked = server.only_request();
    assert_eq!(asked.header("authorization"), Some("Bearer fresh"));
    assert_eq!(asked.header("x-api-key"), None);
    assert_eq!(asked.header("anthropic-beta"), Some("oauth"));
    let system = asked.body["system"].as_array().unwrap();
    assert!(
        system[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("You are Claude Code")
    );
    assert_eq!(system[1]["text"], request().system);

    let server = Server::streaming(&[
        json!({"type": "response.output_text.delta", "delta": "hi"}),
        json!({"type": "response.completed"}),
    ])
    .await;
    let model = Model {
        through: Some(Through::SignIn(Arc::new(Account(&[])))),
        ..server.model(Protocol::OpenAiResponses, "chatgpt", "gpt-5.6")
    };
    let request = Request {
        max_tokens: Some(9),
        ..request()
    };
    answer(&model, request).await.unwrap();
    let asked = server.only_request();
    assert_eq!(asked.body["store"], false);
    assert_eq!(asked.body["stream"], true);
    assert_eq!(asked.body.get("max_output_tokens"), None);
}

/// Repeats what it is asked, and calls a tool the first time it has any.
#[derive(Default)]
struct Echo(Mutex<Vec<Question>>);

impl Program for Echo {
    fn calls_tools(&self) -> bool {
        true
    }

    fn text_only(&self) -> String {
        "text only".into()
    }

    fn answer(&self, question: Question) -> Work<String> {
        let mut asked = self.0.lock().unwrap();
        let answer = if asked.is_empty() {
            "```json\n{\"tool_calls\":[{\"name\":\"search\",\"input\":{\"of\":\"[EMAIL 1]\"}}]}\n```"
        } else {
            "Found [EMAIL 1]."
        };
        asked.push(question);
        Box::pin(async move { Ok(answer.into()) })
    }
}

#[tokio::test]
async fn a_program_answers_calls_tools_and_never_sees_what_is_private() {
    let program = Arc::new(Echo::default());
    let model = Model {
        protocol: Protocol::OpenAiChat,
        provider: "antigravity".into(),
        model: "default".into(),
        address: String::new(),
        key: String::new(),
        effort: None,
        hidden: vec![anlg_pii::Kind::Emails],
        through: Some(Through::Program(program.clone())),
    };
    let user = |text: &str| Message::User {
        text: text.into(),
        images: Vec::new(),
        audio: None,
    };
    let mut talk = Conversation {
        system: "Help.".into(),
        messages: vec![user("Who is ana@example.com?")],
        tools: vec![Tool {
            name: "search".into(),
            description: "Searches".into(),
            input: json!({"type": "object"}),
        }],
        ..Default::default()
    };
    let http = reqwest::Client::new();
    let turns: Vec<_> = converse(&http, &model, talk.clone()).collect().await;
    let [Ok(Turn::Call(call))] = &*turns else {
        panic!("{turns:?}");
    };
    assert_eq!(call.input, json!({"of": "ana@example.com"}));
    talk.messages
        .push(Message::Assistant(vec![Said::Call(call.clone())]));
    talk.messages.push(Message::Tools(vec![ToolResult {
        id: call.id.clone(),
        name: "search".into(),
        output: json!("ana@example.com is Ana"),
        failed: false,
    }]));
    let turns: Vec<_> = converse(&http, &model, talk.clone()).collect().await;
    assert_eq!(turns, [Ok(Turn::Text("Found ana@example.com.".into()))]);
    let asked = program.0.lock().unwrap().clone();
    assert_eq!(asked[0].prompt, "Who is [EMAIL 1]?");
    assert!(asked[0].system.contains("You can call these tools"));
    assert_eq!(
        asked[1].prompt,
        "USER:\nWho is [EMAIL 1]?\n\nASSISTANT:\n{\"tool_calls\":[{\"input\":{\"of\":\"[EMAIL 1]\"},\"name\":\"search\"}]}\n\nTOOL:\nResult of search: \"[EMAIL 1] is Ana\""
    );
    talk.messages = vec![Message::User {
        text: "See".into(),
        images: vec![Image {
            media_type: "image/png".into(),
            bytes: Vec::new(),
        }],
        audio: None,
    }];
    let turns: Vec<_> = converse(&http, &model, talk).collect().await;
    assert_eq!(turns, [Err(Error::Program("text only".into()))]);
}
