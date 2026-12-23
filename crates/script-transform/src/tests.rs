use std::io::{Read, Write};

use super::*;

fn text(source: &str, input: &str) -> Result<String, String> {
    run(source, input, &ScriptContext::default(), false).map(|output| output.text)
}

#[test]
fn a_typescript_function_transforms_the_text() {
    let context = ScriptContext {
        app: Some("Slack".into()),
        language: Some("pt".into()),
    };
    let output = run(
        "type C = { app: string | null; language?: string }\n\
         export default async (text: string, { app, language }: C): Promise<string> => {\n\
           console.log(\"in\", { app })\n\
           return `${text.toUpperCase()} ${app} ${language!}`\n}",
        "olá",
        &context,
        false,
    )
    .unwrap();
    assert_eq!(output.text, "OLÁ Slack pt");
    assert_eq!(output.logs, [r#"in {"app":"Slack"}"#]);
}

#[test]
fn a_script_reaches_nothing_of_the_computer_or_the_app() {
    let found = text(
        "export default () => Object.getOwnPropertyNames(globalThis).filter((name) =>\n\
         /tauri|require|process|deno|bun|host|^os$|^std$|import|worker/i.test(name)).join()",
        "",
    );
    assert_eq!(found.unwrap(), "");
    for source in [
        "import fs from \"node:fs\"\nexport default (t) => t",
        "import x from \"./other.ts\"\nexport default (t) => t",
        "export default async () => (await import(\"os\")).x",
    ] {
        assert!(text(source, "").is_err(), "{source}");
    }
    let refused = text(
        "export default async () => (await fetch(\"http://127.0.0.1:9\")).text()",
        "",
    );
    assert!(
        refused.unwrap_err().contains("isn't allowed"),
        "fetch without approval"
    );
}

#[test]
fn a_script_that_never_ends_or_fills_memory_is_stopped() {
    let limit = Duration::from_millis(200);
    let context = ScriptContext::default();
    let started = Instant::now();
    for source in [
        "export default () => { for (;;) {} }",
        "while (true) {}\nexport default (t) => t",
        "export default async () => { for (;;) await null }",
    ] {
        let error = run_on_thread(source, Some(("", &context)), false, limit).unwrap_err();
        assert!(error.contains("longer than"), "{source}: {error}");
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        text(
            "export default () => { const a = []; for (;;) a.push(\"x\".repeat(1e6) + a.length) }",
            ""
        )
        .is_err()
    );
    assert!(text("const f = () => f() + 1\nexport default f", "").is_err());
    let waits = text("export default () => new Promise(() => {})", "").unwrap_err();
    assert!(waits.contains("nothing is left"), "{waits}");
}

#[test]
fn errors_say_what_and_where() {
    let error = text("export default (text) => {\n  return missing(text)\n}", "").unwrap_err();
    assert!(
        error.contains("missing") && error.contains("script.ts:2"),
        "{error}"
    );
    assert!(
        check("export default (text: string) = text")
            .unwrap_err()
            .starts_with("script.ts:1:")
    );
    assert!(
        check("export const a = 1")
            .unwrap_err()
            .contains("export default")
    );
    assert!(
        text("export default () => 4", "")
            .unwrap_err()
            .contains("must return text")
    );
    assert_eq!(check("export default (text: string) => text"), Ok(()));
}

#[test]
fn an_approval_names_one_source_and_the_hosts_it_reaches() {
    let one = access(
        "export default async (t) => (await fetch(`https://api.example.com/v1?q=${t}`)).text()",
    );
    assert!(one.network && !one.partial);
    assert_eq!(one.hosts, ["api.example.com"]);
    let hidden = access("const get = fetch\nexport default (t) => get(t)");
    assert!(hidden.network && hidden.partial && hidden.hosts.is_empty());
    assert!(!access("export default (t) => t").network);
    assert_ne!(access("fetch(a)").hash, access("fetch(a) ").hash);
}

#[test]
fn an_allowed_script_fetches() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let served = std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        let mut request = [0; 4096];
        let read = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 13\r\nconnection: close\r\n\r\n{\"text\":\"ok\"}")
            .unwrap();
        String::from_utf8_lossy(&request[..read]).into_owned()
    });
    let source = format!(
        "export default async (text) => {{\n\
         const r = await fetch(\"http://{address}/x\", {{ method: \"post\", headers: {{ \"X-A\": 1 }}, body: text }})\n\
         return r.ok ? (await r.json()).text : \"\"\n}}"
    );
    let output = run(&source, "hello", &ScriptContext::default(), true).unwrap();
    assert_eq!(output.text, "ok");
    let request = served.join().unwrap();
    assert!(
        request.starts_with("POST /x") && request.ends_with("hello"),
        "{request}"
    );
}
