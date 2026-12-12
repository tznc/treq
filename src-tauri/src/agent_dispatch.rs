use crate::result_ext::ResultExt;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const HEARTBEAT_INTERVAL_MS: u64 = 2_000;
pub const HEARTBEAT_TIMEOUT_MS: u64 = 15_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentDispatchRequest {
  pub request_id: String,
  pub repo: String,
  pub branch: String,
  pub prompt: String,
  pub mode: String,
  pub agent: String,
  /// Absent from older CLIs.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentDispatchResponse {
  pub status: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
}

impl AgentDispatchResponse {
  pub fn handled() -> Self {
    Self {
      status: "handled".to_string(),
      reason: None,
    }
  }

  pub fn not_handled(reason: impl Into<String>) -> Self {
    Self {
      status: "not_handled".to_string(),
      reason: Some(reason.into()),
    }
  }

  /// The app received the request and chose not to act on it.
  pub fn skipped(reason: impl Into<String>) -> Self {
    Self {
      status: "skipped".to_string(),
      reason: Some(reason.into()),
    }
  }

  pub fn error(reason: impl Into<String>) -> Self {
    Self {
      status: "error".to_string(),
      reason: Some(reason.into()),
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegisteredInstance {
  pub instance_id: String,
  pub pid: u32,
  pub started_at: u64,
  pub last_heartbeat_at: u64,
  pub endpoint: String,
  pub windows: Vec<InstanceWindowSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstanceWindowSnapshot {
  pub window_label: String,
  pub normalized_repo_path: String,
  pub focused: bool,
  pub last_focused_at: Option<u64>,
  /// The window shows this repository as a supporting repository of another
  /// main repository. Windows where it is the main repository win.
  #[serde(default)]
  pub supporting: bool,
}

pub fn now_millis() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap_or_default()
    .as_millis() as u64
}

pub fn normalize_repo_path(path: &str) -> String {
  std::fs::canonicalize(Path::new(path))
    .ok()
    .and_then(|p| p.to_str().map(|s| s.to_string()))
    .unwrap_or_else(|| path.to_string())
}

#[cfg(test)]
fn prune_stale_instances(instances: &mut Vec<RegisteredInstance>, now: u64, timeout_ms: u64) {
  instances.retain(|instance| now.saturating_sub(instance.last_heartbeat_at) <= timeout_ms);
}

pub fn resolve_target_instance<'a>(
  instances: &'a [RegisteredInstance],
  repo_path: &str,
) -> Option<&'a RegisteredInstance> {
  let normalized_repo = normalize_repo_path(repo_path);
  let has_main_window = instances.iter().any(|instance| {
    instance
      .windows
      .iter()
      .any(|w| w.normalized_repo_path == normalized_repo && !w.supporting)
  });

  let mut focused_match: Option<(&RegisteredInstance, u64)> = None;
  let mut recency_match: Option<(&RegisteredInstance, u64)> = None;
  let mut any_match: Option<(&RegisteredInstance, u64)> = None;

  for instance in instances {
    for window in &instance.windows {
      if window.normalized_repo_path != normalized_repo || (has_main_window && window.supporting) {
        continue;
      }

      if window.focused {
        let score = window.last_focused_at.unwrap_or(0);
        if focused_match.map(|(_, s)| score > s).unwrap_or(true) {
          focused_match = Some((instance, score));
        }
      }

      let score = window.last_focused_at.unwrap_or(0);
      if recency_match.map(|(_, s)| score > s).unwrap_or(true) {
        recency_match = Some((instance, score));
      }

      if any_match
        .map(|(_, s)| instance.last_heartbeat_at > s)
        .unwrap_or(true)
      {
        any_match = Some((instance, instance.last_heartbeat_at));
      }
    }
  }

  focused_match
    .map(|(instance, _)| instance)
    .or_else(|| recency_match.map(|(instance, _)| instance))
    .or_else(|| any_match.map(|(instance, _)| instance))
}

pub fn send_dispatch_request(
  endpoint: &str,
  request: &AgentDispatchRequest,
  connect_timeout: Duration,
  io_timeout: Duration,
) -> Result<AgentDispatchResponse, String> {
  let addr = loopback_endpoint(endpoint)?;
  let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)
    .map_err(|e| format!("failed to connect to endpoint {}: {}", endpoint, e))?;

  stream
    .set_read_timeout(Some(io_timeout))
    .map_err(|e| format!("failed to set read timeout: {}", e))?;
  stream
    .set_write_timeout(Some(io_timeout))
    .map_err(|e| format!("failed to set write timeout: {}", e))?;

  let payload = ipc_payload(&addr, request)?;
  stream
    .write_all(&payload)
    .map_err(|e| format!("failed to send dispatch request: {}", e))?;
  stream
    .shutdown(Shutdown::Write)
    .map_err(|e| format!("failed to finish dispatch write: {}", e))?;

  let mut response = String::new();
  stream
    .read_to_string(&mut response)
    .map_err(|e| format!("failed reading dispatch response: {}", e))?;

  serde_json::from_str::<AgentDispatchResponse>(response.trim())
    .map_err(|e| format!("invalid dispatch response payload: {}", e))
}

pub fn bind_ephemeral_listener() -> Result<(TcpListener, String), String> {
  let listener = TcpListener::bind("127.0.0.1:0")
    .map_err(|e| format!("failed to bind local ipc listener: {}", e))?;
  let endpoint = listener
    .local_addr()
    .map_err(|e| format!("failed to read local ipc endpoint: {}", e))?
    .to_string();
  Ok((listener, endpoint))
}

/// The largest request the IPC listener reads.
pub const IPC_MAX_PAYLOAD: u64 = 1024 * 1024;

/// How long a client has to send its whole request.
const IPC_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Connections answered at once; the listener closes any past this.
const IPC_MAX_CONNECTIONS: usize = 64;

/// Answers each connection to `listener` on its own thread with what
/// `answer` returns for the request it sent. A request must arrive within
/// [`IPC_READ_TIMEOUT`] and hold at most [`IPC_MAX_PAYLOAD`] bytes, so a
/// slow or idle client holds up only its own connection, and its first line
/// must be `token` ([`issue_ipc_token`]).
pub fn serve(
  listener: TcpListener,
  token: String,
  answer: impl Fn(&str) -> String + Send + Sync + 'static,
) {
  let token: Arc<str> = token.into();
  let answer = Arc::new(answer);
  let active = Arc::new(AtomicUsize::new(0));
  for stream in listener.incoming() {
    let Ok(stream) = stream else {
      continue;
    };
    if active.fetch_add(1, Ordering::SeqCst) >= IPC_MAX_CONNECTIONS {
      active.fetch_sub(1, Ordering::SeqCst);
      continue;
    }
    let slot = Slot(active.clone());
    let (token, answer) = (token.clone(), answer.clone());
    std::thread::Builder::new()
      .name("treq-ipc".into())
      .spawn(move || {
        let _slot = slot;
        answer_connection(stream, &token, answer.as_ref());
      })
      .warn_on_err("start an ipc connection thread");
  }
}

/// One connection's place in the count; given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
  fn drop(&mut self) {
    self.0.fetch_sub(1, Ordering::SeqCst);
  }
}

fn answer_connection(mut stream: TcpStream, token: &str, answer: &dyn Fn(&str) -> String) {
  let reply = match read_request(&mut stream) {
    Ok(payload) => match authorized(&payload, token) {
      Some(request) => answer(request),
      None => {
        error_json("unauthorized: the request lacks this treq instance's token (~/.treq/ipc)")
      }
    },
    Err(reason) => error_json(reason),
  };
  stream
    .set_write_timeout(Some(IPC_READ_TIMEOUT))
    .and_then(|()| stream.write_all(reply.as_bytes()))
    .best_effort();
}

/// Everything the client writes before it shuts its side down.
fn read_request(stream: &mut TcpStream) -> Result<String, &'static str> {
  let deadline = Instant::now() + IPC_READ_TIMEOUT;
  let mut payload = Vec::new();
  let mut chunk = [0u8; 8192];
  loop {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
      return Err("request timed out");
    }
    match stream.read(&mut chunk) {
      Ok(0) => break,
      Ok(read) => payload.extend_from_slice(&chunk[..read]),
      Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
      Err(_) => return Err("invalid request payload"),
    }
    if payload.len() as u64 > IPC_MAX_PAYLOAD {
      return Err("request payload is too large");
    }
  }
  String::from_utf8(payload).map_err(|_| "invalid request payload")
}

/// The request after the payload's first line, when that line is `token`.
fn authorized<'a>(payload: &'a str, token: &str) -> Option<&'a str> {
  let (given, request) = payload.split_once('\n')?;
  let (given, token) = (given.as_bytes(), token.as_bytes());
  // Compares every byte whatever the first difference, so timing tells nothing.
  let same = given.len() == token.len()
    && given
      .iter()
      .zip(token)
      .fold(0u8, |diff, (a, b)| diff | (a ^ b))
      == 0;
  (same && !token.is_empty()).then_some(request)
}

/// Where each running instance keeps its IPC token, in a file named for its
/// port: `~/.treq/ipc`, readable by its owner only.
pub fn ipc_token_dir() -> Option<PathBuf> {
  #[cfg(test)]
  if let Some(dir) = TEST_IPC_TOKEN_DIR.with(|dir| dir.borrow().clone()) {
    return Some(dir);
  }
  let keys = if cfg!(windows) {
    ["USERPROFILE", "HOME"]
  } else {
    ["HOME", "USERPROFILE"]
  };
  let home = keys
    .into_iter()
    .find_map(|key| std::env::var_os(key).filter(|home| !home.is_empty()))?;
  Some(PathBuf::from(home).join(".treq").join("ipc"))
}

#[cfg(test)]
thread_local! {
  /// This test thread's [`ipc_token_dir`].
  static TEST_IPC_TOKEN_DIR: std::cell::RefCell<Option<PathBuf>> =
    const { std::cell::RefCell::new(None) };
}

/// A fresh random token for the IPC listener on `port`, written to
/// [`ipc_token_dir`] for the CLI to read. When it cannot be written the app
/// still runs, but the CLI cannot reach it.
pub fn issue_ipc_token(port: u16) -> Result<String, String> {
  let mut bytes = [0u8; 32];
  getrandom::fill(&mut bytes).map_err(|e| format!("failed to source randomness: {e}"))?;
  let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
  match ipc_token_dir() {
    Some(dir) => write_ipc_token(&dir, port, &token).warn_on_err("write the ipc token"),
    None => log::warn!("HOME is not set, so the treq CLI cannot reach this instance"),
  }
  Ok(token)
}

fn write_ipc_token(dir: &Path, port: u16, token: &str) -> Result<(), String> {
  let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
  std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
      .map_err(|e| failed(dir, e))?;
  }
  // A new owner-only file renamed into place, never written through a link.
  let temp = dir.join(format!("{port}.{}.tmp", std::process::id()));
  std::fs::remove_file(&temp).best_effort();
  let mut options = std::fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  options
    .open(&temp)
    .and_then(|mut file| file.write_all(token.as_bytes()))
    .and_then(|()| std::fs::rename(&temp, dir.join(port.to_string())))
    .map_err(|e| failed(&temp, e))
}

/// `request` as the IPC listener at `addr` takes it: that instance's token
/// on the first line, then the request's JSON. Without a token file the
/// line is empty, and the instance refuses the request.
pub fn ipc_payload<T: Serialize>(addr: &SocketAddr, request: &T) -> Result<Vec<u8>, String> {
  let token = ipc_token_dir()
    .and_then(|dir| std::fs::read_to_string(dir.join(addr.port().to_string())).ok())
    .unwrap_or_default();
  let mut payload = format!("{}\n", token.trim()).into_bytes();
  serde_json::to_writer(&mut payload, request)
    .map_err(|e| format!("failed to serialize request: {e}"))?;
  Ok(payload)
}

/// Parses an IPC endpoint read from an instance registry. Only loopback
/// addresses: a registry row must never send a request off this machine.
pub fn loopback_endpoint(endpoint: &str) -> Result<SocketAddr, String> {
  let addr: SocketAddr = endpoint
    .parse()
    .map_err(|e| format!("invalid endpoint '{endpoint}': {e}"))?;
  if !addr.ip().is_loopback() {
    return Err(format!(
      "endpoint '{endpoint}' is not on this machine; a treq instance listens on loopback only"
    ));
  }
  Ok(addr)
}

fn error_json(reason: &str) -> String {
  serde_json::to_string(&AgentDispatchResponse::error(reason)).unwrap_or_else(|e| {
    log::error!("Failed to serialize the ipc error reply: {e}");
    format!("{{\"status\":\"error\",\"reason\":\"{reason}\"}}")
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn make_instance(
    id: &str,
    heartbeat: u64,
    windows: Vec<InstanceWindowSnapshot>,
  ) -> RegisteredInstance {
    RegisteredInstance {
      instance_id: id.to_string(),
      pid: 1,
      started_at: 1,
      last_heartbeat_at: heartbeat,
      endpoint: "127.0.0.1:1".to_string(),
      windows,
    }
  }

  #[test]
  fn resolves_focused_before_recency() {
    let repo = normalize_repo_path("/tmp/repo");
    let instances = vec![
      make_instance(
        "a",
        10,
        vec![InstanceWindowSnapshot {
          window_label: "w1".to_string(),
          normalized_repo_path: repo.clone(),
          focused: false,
          last_focused_at: Some(100),
          supporting: false,
        }],
      ),
      make_instance(
        "b",
        10,
        vec![InstanceWindowSnapshot {
          window_label: "w2".to_string(),
          normalized_repo_path: repo,
          focused: true,
          last_focused_at: Some(50),
          supporting: false,
        }],
      ),
    ];

    let selected = resolve_target_instance(&instances, "/tmp/repo").unwrap();
    assert_eq!(selected.instance_id, "b");
  }

  #[test]
  fn resolves_recency_when_no_focused() {
    let repo = normalize_repo_path("/tmp/repo");
    let instances = vec![
      make_instance(
        "a",
        10,
        vec![InstanceWindowSnapshot {
          window_label: "w1".to_string(),
          normalized_repo_path: repo.clone(),
          focused: false,
          last_focused_at: Some(100),
          supporting: false,
        }],
      ),
      make_instance(
        "b",
        10,
        vec![InstanceWindowSnapshot {
          window_label: "w2".to_string(),
          normalized_repo_path: repo,
          focused: false,
          last_focused_at: Some(50),
          supporting: false,
        }],
      ),
    ];

    let selected = resolve_target_instance(&instances, "/tmp/repo").unwrap();
    assert_eq!(selected.instance_id, "a");
  }

  #[test]
  fn prefers_main_window_over_focused_supporting_window() {
    let repo = normalize_repo_path("/tmp/repo");
    let window = |label: &str, focused: bool, supporting: bool| InstanceWindowSnapshot {
      window_label: label.to_string(),
      normalized_repo_path: repo.clone(),
      focused,
      last_focused_at: Some(if focused { 100 } else { 1 }),
      supporting,
    };
    let instances = vec![
      make_instance("supporting", 10, vec![window("w1", true, true)]),
      make_instance("main", 10, vec![window("w2", false, false)]),
    ];

    let selected = resolve_target_instance(&instances, "/tmp/repo").unwrap();
    assert_eq!(selected.instance_id, "main");
  }

  #[test]
  fn falls_back_to_supporting_window_when_no_main_window() {
    let repo = normalize_repo_path("/tmp/repo");
    let instances = vec![make_instance(
      "supporting",
      10,
      vec![InstanceWindowSnapshot {
        window_label: "w1".to_string(),
        normalized_repo_path: repo,
        focused: false,
        last_focused_at: None,
        supporting: true,
      }],
    )];

    let selected = resolve_target_instance(&instances, "/tmp/repo").unwrap();
    assert_eq!(selected.instance_id, "supporting");
  }

  #[test]
  fn prunes_stale_instances_by_heartbeat_timeout() {
    let mut instances = vec![
      make_instance("alive", 95, vec![]),
      make_instance("stale", 10, vec![]),
    ];

    prune_stale_instances(&mut instances, 100, 10);
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].instance_id, "alive");
  }

  const TOKEN: &str = "0123abcd";

  /// Serves `listener` with an answer that echoes the request, counting
  /// the requests it answered.
  fn echo_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let (listener, endpoint) = bind_ephemeral_listener().unwrap();
    let answered = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = answered.clone();
    std::thread::spawn(move || {
      serve(listener, TOKEN.into(), move |payload| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        format!("echo:{payload}")
      })
    });
    (endpoint, answered)
  }

  fn exchange(endpoint: &str, payload: &[u8]) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(endpoint)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(payload)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
  }

  #[test]
  fn an_idle_connection_does_not_block_the_next_client() {
    let (endpoint, _) = echo_server();
    let _idle = TcpStream::connect(&endpoint).unwrap();
    assert_eq!(exchange(&endpoint, b"0123abcd\nhi").unwrap(), "echo:hi");
  }

  #[test]
  fn a_request_without_the_instance_token_is_refused() {
    let (endpoint, answered) = echo_server();
    for payload in [&b"{}"[..], b"\n{}", b"0123abce\n{}", b"0123abc\n{}"] {
      let answer = exchange(&endpoint, payload).unwrap();
      assert!(answer.contains("unauthorized"), "{answer}");
    }
    assert_eq!(answered.load(std::sync::atomic::Ordering::SeqCst), 0);
  }

  #[test]
  fn the_issued_token_is_owner_only_and_leads_each_payload() {
    let dir = tempfile::TempDir::new().unwrap();
    TEST_IPC_TOKEN_DIR.with(|test| *test.borrow_mut() = Some(dir.path().to_path_buf()));
    let token = issue_ipc_token(4242).unwrap();
    let addr = "127.0.0.1:4242".parse().unwrap();
    let payload = ipc_payload(&addr, &serde_json::json!({ "op": "list" })).unwrap();
    TEST_IPC_TOKEN_DIR.with(|test| *test.borrow_mut() = None);

    assert_eq!(token.len(), 64);
    assert_eq!(
      String::from_utf8(payload).unwrap(),
      format!("{token}\n{{\"op\":\"list\"}}")
    );
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
      assert_eq!(mode(&dir.path().join("4242")), 0o600);
      assert_eq!(mode(dir.path()), 0o700);
    }
  }

  #[test]
  fn registry_endpoints_must_be_on_this_machine() {
    loopback_endpoint("127.0.0.1:4242").unwrap();
    loopback_endpoint("[::1]:4242").unwrap();
    for endpoint in ["10.0.0.7:443", "93.184.216.34:443", "[2001:db8::1]:443"] {
      loopback_endpoint(endpoint).unwrap_err();
    }
  }

  #[test]
  fn an_oversize_payload_is_refused_unread() {
    let (endpoint, answered) = echo_server();
    let payload = vec![b'x'; IPC_MAX_PAYLOAD as usize + 1];
    let answer = exchange(&endpoint, &payload).unwrap();
    assert!(answer.contains("too large"), "{answer}");
    assert_eq!(answered.load(std::sync::atomic::Ordering::SeqCst), 0);
  }

  #[test]
  fn normalize_repo_path_matches_relative_and_symlink_forms() {
    let temp = tempfile::TempDir::new().expect("temp");
    let target = temp.path().join("repo");
    std::fs::create_dir_all(&target).expect("mkdir");
    let link = temp.path().join("repo-link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&target, &link).expect("symlink");

    let canonical = normalize_repo_path(target.to_str().unwrap());
    let linked = normalize_repo_path(link.to_str().unwrap());
    assert_eq!(canonical, linked);
  }
}
