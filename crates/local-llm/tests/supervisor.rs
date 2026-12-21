//! The server supervisor against a stand-in for llama-server: a small Python
//! HTTP server that takes llama-server's arguments.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use local_llm::{LaunchRequest, ServerConfig, ServerError, ServerManager, ServerState};

// argv: -c <mode> <count file> <llama-server args...>
// It logs its startup to stderr, as llama-server does, so a failed start
// quotes how far it got.
const STAND_IN: &str = r#"
import http.server, json, os, socket, socketserver, sys, time
started = time.monotonic()
def log(message):
    print(f"stand-in {os.getpid()} +{time.monotonic() - started:.2f}s: {message}", file=sys.stderr, flush=True)
mode, count = sys.argv[1], sys.argv[2]
log(f"{sys.executable} in {mode} mode")
with open(count, "a") as f:
    f.write("start\n")
if mode == "crash":
    print("llama_model_load: error loading model: corrupted file", file=sys.stderr)
    sys.exit(1)
if mode == "gpu-crash" and "GGML_VK_VISIBLE_DEVICES" not in os.environ:
    print("ggml_vulkan: vk::Device::createBuffer: ErrorDeviceLost", file=sys.stderr)
    os.abort()
port = int(sys.argv[sys.argv.index("--port") + 1])
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        if self.path == "/health":
            body = {"status": "ok"}
        elif self.path == "/slots":
            body = [{"id": 0, "is_processing": mode == "busy"}]
        else:
            self.send_response(404)
            self.end_headers()
            return
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
class Server(http.server.HTTPServer):
    # HTTPServer looks up its address's host name between binding and
    # listening, which can stall for many seconds on macOS. llama-server
    # makes no such lookup.
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = "127.0.0.1", port
if mode == "taken-once" and sum(1 for _ in open(count)) == 1:
    blocker = socket.socket()
    blocker.bind(("127.0.0.1", port))
    blocker.listen()
server = Server(("127.0.0.1", port), Handler, bind_and_activate=False)
# Another test's stand-in can take the port between the supervisor finding
# it free and this bind. llama-server then says it couldn't bind and the
# supervisor picks another port, so the stand-in says the same.
try:
    server.server_bind()
except OSError:
    print(f"main: couldn't bind HTTP server socket, hostname: 127.0.0.1, port: {port}", file=sys.stderr)
    sys.exit(1)
server.server_activate()
log(f"listening on {port}")
server.serve_forever()
"#;

struct StandIn {
    dir: tempfile::TempDir,
    states: Arc<Mutex<Vec<ServerState>>>,
}

impl StandIn {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            states: Arc::default(),
        }
    }

    fn count_file(&self) -> PathBuf {
        self.dir.path().join("starts")
    }

    fn starts(&self) -> usize {
        std::fs::read_to_string(self.count_file())
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    fn manager(&self, mode: &str, idle_stop_after: Duration) -> ServerManager {
        self.manager_with(mode, idle_stop_after, false)
    }

    fn manager_with(
        &self,
        mode: &str,
        idle_stop_after: Duration,
        cpu_fallback: bool,
    ) -> ServerManager {
        let mut config = ServerConfig::new(python3(), self.dir.path().join("state"));
        config.leading_args = vec![
            "-c".into(),
            STAND_IN.into(),
            mode.into(),
            self.count_file().into(),
        ];
        config.idle_stop_after = idle_stop_after;
        config.idle_poll_interval = Duration::from_millis(100);
        config.start_timeout = Duration::from_secs(20);
        config.cpu_fallback = cpu_fallback;
        let states = self.states.clone();
        ServerManager::new(config, move |state| {
            states.lock().unwrap().push(state.clone())
        })
    }
}

fn python3() -> PathBuf {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join("python3"))
        .find(|path| path.is_file())
        .expect("these tests need python3 on PATH")
}

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        model_path: Path::new("/models/none.gguf").to_path_buf(),
        context: 8192,
        speculative: false,
    }
}

// A server that dies while loading must not be restarted forever: after
// three failed starts Librelog stops trying until someone asks again.
#[tokio::test]
async fn three_failed_starts_stop_retries_until_stopped() {
    let stand_in = StandIn::new();
    let manager = stand_in.manager("crash", Duration::from_secs(300));

    for attempt in 1..=3 {
        let error = manager.ensure(request("qwen3-4b")).await.unwrap_err();
        assert!(matches!(error, ServerError::StartFailed(_)), "{error:?}");
        assert!(error.to_string().contains("corrupted file"), "{error}");
        assert!(matches!(
            manager.state(),
            ServerState::Failed { attempts, gave_up, .. } if attempts == attempt && gave_up == (attempt == 3)
        ));
    }

    let error = manager.ensure(request("qwen3-4b")).await.unwrap_err();
    assert!(matches!(error, ServerError::GaveUp(_)), "{error:?}");
    assert_eq!(stand_in.starts(), 3);

    manager.stop().await;
    assert_eq!(manager.state(), ServerState::Stopped);
    let _ = manager.ensure(request("qwen3-4b")).await.unwrap_err();
    assert_eq!(stand_in.starts(), 4);
}

// The port is chosen before the server starts, so something else can take it
// in between. That must cost a second start, not a failed one.
#[tokio::test]
async fn a_port_taken_before_the_server_binds_is_tried_again() {
    let stand_in = StandIn::new();
    let manager = stand_in.manager("taken-once", Duration::from_secs(300));

    manager
        .ensure(request("qwen3-4b"))
        .await
        .unwrap_or_else(|error| panic!("{error} (stand-in: {})", python3().display()));
    assert!(matches!(manager.state(), ServerState::Ready { .. }));
    assert_eq!(stand_in.starts(), 2);

    manager.stop().await;
}

// A Vulkan driver that aborts the server must not keep Linux users from
// their built-in model: the next start hides the GPU, and later ones stay on
// the CPU.
#[tokio::test]
async fn server_that_dies_on_the_gpu_starts_again_on_the_cpu() {
    let stand_in = StandIn::new();
    let manager = stand_in.manager_with("gpu-crash", Duration::from_secs(300), true);

    manager.ensure(request("qwen3-4b")).await.unwrap();
    assert_eq!(stand_in.starts(), 2);

    manager.stop().await;
    manager.ensure(request("qwen3-4b")).await.unwrap();
    assert_eq!(stand_in.starts(), 3);
    manager.stop().await;
}

// The server holds gigabytes of memory, so it stops once idle, but never
// while a slot is still generating.
#[tokio::test]
async fn idle_server_stops_but_a_busy_one_keeps_running() {
    let stand_in = StandIn::new();
    let idle = stand_in.manager("ok", Duration::from_millis(300));
    let endpoint = idle
        .ensure(request("qwen3-4b"))
        .await
        .unwrap_or_else(|error| panic!("{error} (stand-in: {})", python3().display()));
    assert!(endpoint.base_url.starts_with("http://127.0.0.1:"));
    assert_eq!(endpoint.api_key.len(), 64);
    assert!(matches!(
        idle.state(),
        ServerState::Ready { context: 8192, .. }
    ));

    wait_for(|| idle.state() == ServerState::Stopped).await;
    assert!(
        reqwest::get(format!(
            "{}/health",
            endpoint.base_url.trim_end_matches("/v1")
        ))
        .await
        .is_err()
    );

    let busy = stand_in.manager("busy", Duration::from_millis(300));
    busy.ensure(request("qwen3-4b"))
        .await
        .unwrap_or_else(|error| panic!("{error} (stand-in: {})", python3().display()));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(matches!(busy.state(), ServerState::Ready { .. }));
    busy.stop().await;
}

async fn wait_for(condition: impl Fn() -> bool) {
    for _ in 0..100 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("condition not met within 10 seconds");
}
