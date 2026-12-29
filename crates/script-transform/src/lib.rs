//! The person's own transformations of dictated text: one TypeScript function
//! each, run in an embedded QuickJS engine made for that run alone.
//!
//! A script gets the text, the app it goes to and its language, and gives the
//! text back. It has no files, programs, environment or app commands, and
//! nothing survives from one run to the next. `fetch` exists but is refused
//! until the person allows this exact script to use the network: the approval
//! is the source's SHA-256, so any change to the source asks again. Every run
//! is held to a time, memory and stack limit.
//!
//! The engine, the limits and approval by content hash follow Hex's
//! `src/personal_commands` (MIT, © 2026 Christopher Langton).

pub mod chain;
mod fetch;
mod trust;
mod typescript;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Exception, Function, Module, Object, Runtime, Value,
};
use serde::{Deserialize, Serialize};

pub use trust::{ScriptAccess, access};

/// The longest script, in bytes.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// How long a script may take, and one allowed to use the network.
pub const TIME_LIMIT: Duration = Duration::from_secs(2);
pub const NETWORK_TIME_LIMIT: Duration = Duration::from_secs(10);

const MEMORY_LIMIT: usize = 64 << 20;
const STACK_LIMIT: usize = 512 << 10;
/// QuickJS's own limit, plus room for the host's frames.
const THREAD_STACK: usize = 4 << 20;
const MAX_OUTPUT_BYTES: usize = 1 << 20;
const MAX_LOG_BYTES: usize = 8 * 1024;
const HOST_JS: &str = include_str!("host.js");
/// What errors call the script.
const MODULE: &str = "script.ts";

/// What a script is told about the dictation.
#[derive(Clone, Debug, Default, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptContext {
    /// The name of the app the text goes to.
    pub app: Option<String>,
    /// The language code it was spoken in, when known.
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub text: String,
    /// What it wrote to the console, one entry a line, cut at 8 KB.
    pub logs: Vec<String>,
}

/// Why `source` can't be a script, or `Ok` when it loads and exports a
/// function. Runs its top level, without the network.
pub fn check(source: &str) -> Result<(), String> {
    run_on_thread(source, None, false, TIME_LIMIT).map(|_| ())
}

/// `text` as the script gives it back. `network` lets `fetch` out: pass it
/// only for a source whose [`access`] hash the person approved.
pub fn run(
    source: &str,
    text: &str,
    context: &ScriptContext,
    network: bool,
) -> Result<Output, String> {
    let limit = if network {
        NETWORK_TIME_LIMIT
    } else {
        TIME_LIMIT
    };
    run_on_thread(source, Some((text, context)), network, limit)
}

fn run_on_thread(
    source: &str,
    input: Option<(&str, &ScriptContext)>,
    network: bool,
    limit: Duration,
) -> Result<Output, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("dictation-script".into())
            .stack_size(THREAD_STACK)
            .spawn_scoped(scope, || execute(source, input, network, limit))
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "the script engine stopped unexpectedly".to_string())?
    })
}

fn execute(
    source: &str,
    input: Option<(&str, &ScriptContext)>,
    network: bool,
    limit: Duration,
) -> Result<Output, String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "the script is longer than {} KB",
            MAX_SOURCE_BYTES / 1024
        ));
    }
    let code = typescript::strip(source).map_err(|error| format!("{MODULE}:{error}"))?;
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(MEMORY_LIMIT);
    runtime.set_max_stack_size(STACK_LIMIT);
    let deadline = Instant::now() + limit;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&runtime).map_err(|error| error.to_string())?;
    let logs = Rc::new(RefCell::new(Logs::default()));
    let requests = Rc::new(fetch::Requests::new(network, deadline));
    let result = context.with(|ctx| {
        evaluate(&ctx, code, input, &logs, &requests, deadline, limit)
            .catch(&ctx)
            .unwrap_or_else(|error| Err(describe(error, deadline, limit)))
    });
    let text = result?;
    if text.len() > MAX_OUTPUT_BYTES {
        return Err("the script returned more than 1 MB of text".into());
    }
    let logs = std::mem::take(&mut logs.borrow_mut().lines);
    Ok(Output { text, logs })
}

fn evaluate<'js>(
    ctx: &Ctx<'js>,
    code: String,
    input: Option<(&str, &ScriptContext)>,
    logs: &Rc<RefCell<Logs>>,
    requests: &Rc<fetch::Requests>,
    deadline: Instant,
    limit: Duration,
) -> rquickjs::Result<Result<String, String>> {
    let host = Object::new(ctx.clone())?;
    let lines = logs.clone();
    host.set(
        "log",
        Function::new(ctx.clone(), move |line: String| {
            lines.borrow_mut().push(line);
        })?,
    )?;
    let sender = requests.clone();
    host.set(
        "request",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, request: String| {
            sender
                .start(&request)
                .map_err(|error| Exception::throw_type(&ctx, &error))
        })?,
    )?;
    ctx.globals().set("__host", host)?;
    let settle: Function = ctx.eval(HOST_JS)?;

    let (module, promise) = Module::declare(ctx.clone(), MODULE, code)?.eval()?;
    // A top-level await that waits for something settles here too.
    if let Err(error) = wait(&promise, &settle, requests, deadline, limit)? {
        return Ok(Err(error));
    }
    promise.finish::<()>()?;
    let exported: Value = module
        .get("default")
        .unwrap_or(Value::new_undefined(ctx.clone()));
    let Some(transform) = exported.into_function() else {
        return Ok(Err(
            "the script must export a function: export default (text) => text".into(),
        ));
    };
    let Some((text, context)) = input else {
        return Ok(Ok(String::new()));
    };
    let about = Object::new(ctx.clone())?;
    about.set("app", context.app.as_deref())?;
    about.set("language", context.language.as_deref())?;
    let returned: Value = transform.call((text, about))?;
    let value = match returned.as_promise() {
        Some(promise) => {
            if let Err(error) = wait(promise, &settle, requests, deadline, limit)? {
                return Ok(Err(error));
            }
            promise.finish::<Value>()?
        }
        None => returned,
    };
    Ok(match value.as_string() {
        Some(text) => Ok(text.to_string()?),
        None => Err(format!(
            "the script must return text, not {}",
            value.type_name()
        )),
    })
}

/// Runs QuickJS's jobs and hands `fetch` its answers until `promise` settles.
fn wait<'js>(
    promise: &rquickjs::Promise<'js>,
    settle: &Function<'js>,
    requests: &fetch::Requests,
    deadline: Instant,
    limit: Duration,
) -> rquickjs::Result<Result<(), String>> {
    loop {
        match promise.finish::<Value>() {
            Err(rquickjs::Error::WouldBlock) => {}
            settled => return settled.map(|_| Ok(())),
        }
        if Instant::now() >= deadline {
            return Ok(Err(timed_out(limit)));
        }
        match requests.next() {
            fetch::Next::Answer(id, Ok(answer)) => {
                settle.call::<_, ()>((id, None::<String>, answer))?;
            }
            fetch::Next::Answer(id, Err(error)) => {
                settle.call::<_, ()>((id, Some(error), None::<String>))?;
            }
            fetch::Next::TimedOut => return Ok(Err(timed_out(limit))),
            fetch::Next::NothingPending => {
                return Ok(Err(
                    "the script waits for a promise that nothing is left to settle".into(),
                ));
            }
        }
    }
}

fn timed_out(limit: Duration) -> String {
    format!("the script took longer than {} seconds", limit.as_secs())
}

/// The error and where in the script it happened.
fn describe(error: CaughtError<'_>, deadline: Instant, limit: Duration) -> String {
    if Instant::now() >= deadline {
        return timed_out(limit);
    }
    match error {
        CaughtError::Exception(exception) => {
            let name = exception
                .as_object()
                .get::<_, String>("name")
                .unwrap_or_else(|_| "Error".into());
            let mut text = format!("{name}: {}", exception.message().unwrap_or_default());
            if let Some(frame) = exception.stack().as_deref().and_then(|stack| {
                stack
                    .lines()
                    .map(str::trim)
                    .find(|frame| frame.contains(MODULE))
            }) {
                text.push_str(&format!(" ({frame})"));
            }
            text
        }
        // QuickJS throws null when it can't even allocate its error.
        CaughtError::Value(value) if value.is_null() => "the script ran out of memory".into(),
        CaughtError::Value(value) => format!(
            "the script threw {}",
            value
                .as_string()
                .and_then(|text| text.to_string().ok())
                .unwrap_or_else(|| format!("a {}", value.type_name()))
        ),
        CaughtError::Error(error) => error.to_string(),
    }
}

#[derive(Default)]
struct Logs {
    lines: Vec<String>,
    bytes: usize,
}

impl Logs {
    fn push(&mut self, mut line: String) {
        let room = MAX_LOG_BYTES.saturating_sub(self.bytes);
        if room == 0 {
            return;
        }
        line.truncate(line.floor_char_boundary(room));
        // A line's break counts, so empty ones run out too.
        self.bytes += line.len() + 1;
        self.lines.push(line);
    }
}

/// Counts the ids of `fetch`'s requests.
#[derive(Default)]
struct Ids(Cell<u32>);

impl Ids {
    fn next(&self) -> u32 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }
}

#[cfg(test)]
mod tests;
