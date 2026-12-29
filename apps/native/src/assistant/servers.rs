//! The person's own MCP servers, whose tools the assistant can use.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use anlg_db_core::Db;
use anlg_llm_client::Tool;
use anlg_mcp_client::{Manager, McpServerConfig, McpTool, McpTransport};
use anlg_pii::Redactor;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use unicode_normalization::UnicodeNormalization as _;

use crate::{i18n::tr, store::Settings};

pub const SETTING: &str = "chat_mcp_servers";
/// What the names of their tools begin with.
const PREFIX: &str = "mcp__";
/// The longest name that every provider takes.
const LONGEST_NAME: usize = 64;
/// How long what a server said about its tools holds.
const FRESH: Duration = Duration::from_secs(5 * 60);
/// A question goes without the tools of a server that takes longer to start.
/// It goes on starting, for the next one.
const WAIT: Duration = Duration::from_secs(5);

/// Read-only is what the server says of a tool, so one that the person doesn't
/// trust should ask always.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Writes,
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransport,
    pub ask: Ask,
    /// Tools the assistant must not see.
    #[serde(rename = "disabledTools")]
    pub disabled: Vec<String>,
}

impl McpServer {
    /// One that was just added is off, and asks before it changes something.
    pub fn new(id: String, name: String, transport: McpTransport) -> Self {
        Self {
            id,
            name,
            enabled: false,
            transport,
            ask: Ask::Writes,
            disabled: Vec::new(),
        }
    }

    pub fn all(settings: &Settings) -> Vec<Self> {
        settings
            .list(SETTING)
            .iter()
            .filter_map(Self::read)
            .collect()
    }

    fn read(entry: &Value) -> Option<Self> {
        let disabled = entry["disabledTools"].as_array().into_iter().flatten();
        Some(Self {
            enabled: entry["enabled"] == true,
            ask: if entry["ask"] == "always" {
                Ask::Always
            } else {
                Ask::Writes
            },
            disabled: disabled
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
            ..Self::new(
                entry["id"].as_str()?.to_owned(),
                entry["name"].as_str()?.to_owned(),
                McpTransport::deserialize(&entry["transport"]).ok()?,
            )
        })
    }

    /// The command line or the address.
    pub fn target(&self) -> String {
        match &self.transport {
            McpTransport::Stdio { command, args, .. } => {
                let words = std::iter::once(command).chain(args);
                words.map(String::as_str).collect::<Vec<_>>().join(" ")
            }
            McpTransport::Http { url, .. } => url.clone(),
        }
    }

    fn config(&self) -> McpServerConfig {
        McpServerConfig {
            id: self.id.clone(),
            name: self.name.clone(),
            transport: self.transport.clone(),
        }
    }

    /// Nothing that it is sent leaves this computer. One that is a command
    /// usually talks to an online service.
    fn stays_here(&self) -> bool {
        match &self.transport {
            McpTransport::Http { url, .. } => {
                reqwest::Url::parse(url).is_ok_and(|url| anlg_file::is_loopback(&url))
            }
            McpTransport::Stdio { .. } => false,
        }
    }
}

/// Splits a command line as a shell does with plain words and quotes.
pub fn split_command(line: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)"#).unwrap());
    static ESCAPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(.)").unwrap());
    let words = WORD.captures_iter(line).map(|word| match word.get(1) {
        Some(quoted) => ESCAPED.replace_all(quoted.as_str(), "$1").into_owned(),
        None => {
            let word = word.get(2).or(word.get(3));
            word.map_or(String::new(), |word| word.as_str().to_owned())
        }
    });
    words.collect()
}

/// Reads "KEY=value" (environment) or "Name: value" (headers) lines. The first
/// `=` or `:` ends the name, so values may have either.
pub fn pairs_of(text: &str) -> BTreeMap<String, String> {
    let pairs = text.lines().filter_map(|line| {
        let (key, value) = line.split_once(['=', ':'])?;
        let key = key.trim();
        (!key.is_empty()).then(|| (key.to_owned(), value.trim().to_owned()))
    });
    pairs.collect()
}

fn slug(text: &str) -> String {
    static OTHERS: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^A-Za-z0-9_-]+").unwrap());
    let text: String = text.nfkd().collect();
    let text = OTHERS.replace_all(&text, "_");
    match text.trim_matches('_') {
        "" => "x".to_owned(),
        text => text.to_owned(),
    }
}

fn name_for_the_model(server: &str, tool: &str, taken: &HashSet<String>) -> String {
    let mut base = format!("{PREFIX}{}__{}", slug(server), slug(tool));
    base.truncate(LONGEST_NAME);
    let mut name = base.clone();
    let mut number = 2;
    while taken.contains(&name) {
        let end = format!("_{number}");
        name = format!("{}{end}", &base[..base.len().min(LONGEST_NAME - end.len())]);
        number += 1;
    }
    name
}

pub fn is_of_a_server(tool: &str) -> bool {
    tool.starts_with(PREFIX)
}

/// The text of what a server answered, when it has any.
pub fn text_of(output: &Value) -> Option<String> {
    let blocks = output["content"].as_array()?.iter();
    let texts: Vec<_> = blocks
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect();
    Some(texts.join("\n")).filter(|text| !text.is_empty())
}

/// A tool of a server, for one question.
#[derive(Clone)]
pub struct Offered {
    name: String,
    server: Arc<McpServer>,
    tool: McpTool,
}

impl Offered {
    pub fn all(servers: Vec<(McpServer, Arc<Vec<McpTool>>)>) -> Vec<Self> {
        let mut taken = HashSet::new();
        let mut offered = Vec::new();
        for (server, tools) in servers {
            let server = Arc::new(server);
            for tool in tools.iter() {
                if server.disabled.contains(&tool.name) {
                    continue;
                }
                let name = name_for_the_model(&server.name, &tool.name, &taken);
                taken.insert(name.clone());
                offered.push(Self {
                    name,
                    server: server.clone(),
                    tool: tool.clone(),
                });
            }
        }
        offered
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn server_name(&self) -> &str {
        &self.server.name
    }

    pub fn title(&self) -> &str {
        self.tool.title.as_ref().unwrap_or(&self.tool.name)
    }

    pub fn asks(&self) -> bool {
        self.server.ask == Ask::Always || !self.tool.read_only
    }

    pub fn definition(&self) -> Tool {
        let mut description = format!(
            "Tool \"{}\" of the user's MCP server \"{}\".",
            self.title(),
            self.server.name
        );
        if let Some(more) = self.tool.description.as_deref().filter(|it| !it.is_empty()) {
            description.push(' ');
            description.push_str(more);
        }
        Tool {
            name: self.name.clone(),
            description,
            input: self.tool.input_schema.clone(),
        }
    }
}

type Known = (McpTransport, Instant, Arc<Vec<McpTool>>);

/// The connections to the servers. A server starts when its tools are first
/// needed.
#[derive(Clone)]
pub struct Servers {
    manager: Arc<Manager>,
    known: Arc<Mutex<HashMap<String, Known>>>,
    runtime: Handle,
}

impl Servers {
    pub(super) fn new(runtime: Handle) -> Self {
        Self {
            manager: Arc::default(),
            known: Arc::default(),
            runtime,
        }
    }

    /// The tools of a server, or why there are none.
    pub fn tools(
        &self,
        server: &McpServer,
    ) -> tokio::task::JoinHandle<Result<Arc<Vec<McpTool>>, String>> {
        let (this, config) = (self.clone(), server.config());
        self.runtime.spawn(async move {
            {
                let known = this.known.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some((transport, at, tools)) = known.get(&config.id)
                    && *transport == config.transport
                    && at.elapsed() < FRESH
                {
                    return Ok(tools.clone());
                }
            }
            let tools = this.manager.list_tools(&config).await;
            let tools = Arc::new(tools.map_err(|error| error.to_string())?);
            this.known
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(config.id, (config.transport, Instant::now(), tools.clone()));
            Ok(tools)
        })
    }

    /// The tools of every server that is on and answered.
    pub(super) async fn offered(&self, settings: &Settings) -> Vec<Offered> {
        let on = McpServer::all(settings)
            .into_iter()
            .filter(|server| server.enabled);
        let asked: Vec<_> = on.map(|server| (self.tools(&server), server)).collect();
        let answers = asked.into_iter().map(|(tools, server)| async move {
            match tokio::time::timeout(WAIT, tools).await {
                Ok(Ok(Ok(tools))) => Some((server, tools)),
                failed => {
                    tracing::warn!(?failed, "an MCP server gave no tools");
                    None
                }
            }
        });
        let answers = futures::future::join_all(answers).await;
        Offered::all(answers.into_iter().flatten().collect())
    }

    /// Uses a tool, with the private data hidden from a server elsewhere.
    pub(super) async fn call(
        &self,
        db: &Db,
        tool: &Offered,
        input: &Value,
    ) -> Result<Value, String> {
        let mut input = match input {
            Value::Null => json!({}),
            input => input.clone(),
        };
        let mut redactor = None;
        if !tool.server.stays_here() {
            let not_hidden = |error: String| {
                tracing::error!(error, "private data could not be hidden");
                tr("Librelog couldn't hide the private data in this text, so nothing was sent.")
                    .to_string()
            };
            let settings = Settings::load(db).await;
            let settings = settings.map_err(|error| not_hidden(error.to_string()))?;
            let chosen = settings.text(anlg_pii::SETTING);
            let kinds = anlg_pii::kinds_from_setting(Some(&chosen)).map_err(not_hidden)?;
            if !kinds.is_empty() {
                let mut hiding = Redactor::new(kinds);
                hiding.reserve(&input.to_string());
                hiding.redact_json(&mut input);
                redactor = Some(hiding);
            }
        }
        let config = tool.server.config();
        let call = self.manager.call_tool(&config, &tool.tool.name, input);
        let result = call.await.map_err(|error| error.to_string())?;
        let mut result = serde_json::to_value(result).map_err(|error| error.to_string())?;
        if let Some(redactor) = redactor {
            redactor.restore_json(&mut result);
        }
        Ok(result)
    }

    /// Stops a server that was removed or turned off.
    pub fn disconnect(&self, id: &str) {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        let (manager, id) = (self.manager.clone(), id.to_owned());
        self.runtime
            .spawn(async move { manager.disconnect(&id).await });
    }

    pub(super) fn disconnect_all(&self) -> impl Future<Output = ()> + use<> {
        let manager = self.manager.clone();
        let work = self
            .runtime
            .spawn(async move { manager.disconnect_all().await });
        async move {
            let _ = work.await;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;

    /// Answers with what it is sent as `text`. "read" only reads and "write"
    /// doesn't. All that it is asked goes to the file.
    pub fn echo(id: &str, log: &std::path::Path) -> McpServer {
        const SCRIPT: &str = r#"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"echo","version":"1"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"read","description":"Finds issues","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}},"annotations":{"readOnlyHint":true}},{"name":"write","title":"Create issue","description":"Creates an issue","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"tools/call"'*)
      text=$(printf '%s' "$line" | sed -n 's/.*"text":"\([^"]*\)".*/\1/p')
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"echo: %s"}]}}\n' "$id" "$text" ;;
  esac
done
"#;
        let env = BTreeMap::from([("LOG".to_owned(), log.display().to_string())]);
        McpServer {
            enabled: true,
            ..McpServer::new(
                id.into(),
                "Linear Tools".into(),
                McpTransport::Stdio {
                    command: "/bin/sh".into(),
                    args: vec!["-c".into(), SCRIPT.into()],
                    env,
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_was_not_written_whole_is_off_and_asks() {
        let entry =
            json!({"id": "a", "name": "A", "transport": {"kind": "http", "url": "https://x"}});
        let server = McpServer::read(&entry).unwrap();
        assert!(!server.enabled && server.ask == Ask::Writes && server.disabled.is_empty());
        assert_eq!(server.target(), "https://x");
        for bad in [
            json!({"id": "b", "name": "B", "transport": {"kind": "stdio"}}),
            json!("junk"),
        ] {
            assert_eq!(McpServer::read(&bad), None);
        }
        let mut whole = McpServer::new("c".into(), "C".into(), server.transport);
        whole.ask = Ask::Always;
        whole.disabled = vec!["x".into()];
        let written = serde_json::to_value(&whole).unwrap();
        assert_eq!(written["ask"], "always");
        assert_eq!(written["disabledTools"], json!(["x"]));
        assert_eq!(McpServer::read(&written), Some(whole));
    }

    #[test]
    fn a_command_and_its_variables_are_read_as_typed() {
        assert_eq!(
            split_command(r#"npx -y "@scope/ser\"ver" --dir 'My Files'"#),
            ["npx", "-y", "@scope/ser\"ver", "--dir", "My Files"]
        );
        let pairs = pairs_of("API_KEY=a:b\nAuthorization: Bearer t=1\n\nbad\n=x");
        let expected = [("API_KEY", "a:b"), ("Authorization", "Bearer t=1")];
        assert_eq!(
            pairs,
            expected
                .map(|(key, value)| (key.into(), value.into()))
                .into()
        );
    }

    #[test]
    fn the_names_of_tools_are_ones_that_providers_take() {
        let mut taken = HashSet::new();
        let first = name_for_the_model("Linear Tools", "list.issues", &taken);
        assert_eq!(first, "mcp__Linear_Tools__list_issues");
        taken.insert(first);
        assert_eq!(
            name_for_the_model("Linear Tools", "list issues", &taken),
            "mcp__Linear_Tools__list_issues_2"
        );
        let long = name_for_the_model(&"s".repeat(80), "t", &taken);
        assert_eq!(long.len(), LONGEST_NAME);
        taken.insert(long);
        let other = name_for_the_model(&"s".repeat(80), "t", &taken);
        assert!(other.len() == LONGEST_NAME && other.ends_with("_2"));
    }

    #[test]
    fn only_an_address_of_this_computer_stays_here() {
        let http = |url: &str| {
            let transport = McpTransport::Http {
                url: url.into(),
                headers: BTreeMap::new(),
            };
            McpServer::new("a".into(), "A".into(), transport).stays_here()
        };
        assert!(http("http://127.0.0.1:8080/mcp") && http("http://localhost/mcp"));
        assert!(!http("https://example.com/mcp") && !http("nothing"));
        assert!(!testing::echo("a", std::path::Path::new("x")).stays_here());
    }
}
