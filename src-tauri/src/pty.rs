use crate::lock_ext::LockExt;
use crate::result_ext::ResultExt;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::thread;

/// `en_US.UTF-8` isn't always generated on Linux; `C.UTF-8` is.
const UTF8_LOCALE: &str = if cfg!(target_os = "macos") {
  "en_US.UTF-8"
} else {
  "C.UTF-8"
};

/// The `LANG` a shell needs when the app has no locale, as when macOS
/// launches it from the Dock: without one, shells treat UTF-8 text such as
/// `»` as raw bytes.
fn default_locale(var: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
  let set = ["LC_ALL", "LC_CTYPE", "LANG"]
    .iter()
    .any(|name| var(name).is_some_and(|value| !value.is_empty()));
  (!set).then_some(UTF8_LOCALE)
}

/// Receives each chunk of a session's output, as the bytes read.
pub type PtyOutput = Box<dyn Fn(&[u8]) + Send + 'static>;

/// Process a chunk of bytes, handling incomplete UTF-8 sequences at boundaries.
///
/// - `pending`: mutable buffer containing incomplete bytes from the previous chunk
/// - `new_bytes`: the new bytes read from the PTY
///
/// Returns a valid UTF-8 String, potentially leaving trailing incomplete bytes in `pending`.
#[derive(Default)]
pub(crate) struct Utf8StreamDecoder {
  pending: Vec<u8>,
}

impl Utf8StreamDecoder {
  pub(crate) fn new() -> Self {
    Self::default()
  }

  pub(crate) fn push(&mut self, new_bytes: &[u8]) -> String {
    self.pending.extend_from_slice(new_bytes);
    let mut output = String::new();

    loop {
      match std::str::from_utf8(&self.pending) {
        Ok(valid) => {
          output.push_str(valid);
          self.pending.clear();
          break;
        }
        Err(error) => {
          let valid_up_to = error.valid_up_to();
          output.push_str(std::str::from_utf8(&self.pending[..valid_up_to]).unwrap_or_default());
          match error.error_len() {
            None => {
              self.pending.drain(..valid_up_to);
              break;
            }
            Some(invalid_len) => {
              output.push('�');
              self.pending.drain(..valid_up_to + invalid_len);
            }
          }
        }
      }
    }

    output
  }

  /// Whether a character is waiting for its remaining bytes.
  pub(crate) fn has_pending(&self) -> bool {
    !self.pending.is_empty()
  }

  pub(crate) fn finish(&mut self) -> String {
    let output = String::from_utf8_lossy(&self.pending).into_owned();
    self.pending.clear();
    output
  }
}

/// Strip ANSI escape sequences from a string.
#[expect(clippy::expect_used, reason = "constant pattern")]
pub fn strip_ansi_codes(s: &str) -> String {
  // Match CSI sequences (including private modes like ?1h), OSC sequences, and charset designations
  static ANSI_RE: OnceLock<Regex> = OnceLock::new();
  let re = ANSI_RE.get_or_init(|| {
    Regex::new(r"\x1b\[[\x20-\x3f]*[\x30-\x3f]*[\x40-\x7e]|\x1b\][^\x07]*\x07|\x1b\([A-Z]|\x1b[=>]")
      .expect("ANSI pattern is a valid regex")
  });
  re.replace_all(s, "").to_string()
}

/// Check if a line's content overlaps with the auto_command text.
/// Uses 20-char sliding window substring matching (char-based, not byte-based).
pub fn line_matches_auto_command(stripped_line: &str, auto_command: &str) -> bool {
  let trimmed = stripped_line.trim();
  let chars: Vec<char> = trimmed.chars().collect();
  if chars.len() < 20 {
    return false;
  }
  for i in 0..=(chars.len() - 20) {
    let window: String = chars[i..i + 20].iter().collect();
    if auto_command.contains(&window) {
      return true;
    }
  }
  false
}

/// Hides the shell's echo of a command typed into a PTY, and nothing else.
///
/// Output before the echo (the shell prompt, blank lines) is hidden. The
/// first line that overlaps the command starts the echo; the shell then
/// echoes each remaining line of the command once, in order (a quoted prompt
/// can span several lines). After the last one, the filter is done and all
/// output passes through untouched, so an agent that repeats the prompt or
/// prints blank lines at startup keeps that output.
pub struct EchoFilter {
  command: String,
  lines: Vec<String>,
  state: EchoState,
}

enum EchoState {
  BeforeEcho,
  Echoing { next_line: usize },
  Done,
}

impl EchoFilter {
  pub fn new(command: &str) -> Self {
    let command = command.trim_end_matches(['\r', '\n']).to_string();
    let lines = command
      .split('\n')
      .map(|line| line.trim_end_matches('\r').trim_end().to_string())
      .collect();
    Self {
      command,
      lines,
      state: EchoState::BeforeEcho,
    }
  }

  /// Whether this filter was built for `command`.
  pub fn is_for(&self, command: &str) -> bool {
    self.command == command.trim_end_matches(['\r', '\n'])
  }

  pub fn seen_echo(&self) -> bool {
    !matches!(self.state, EchoState::BeforeEcho)
  }

  pub fn is_done(&self) -> bool {
    matches!(self.state, EchoState::Done)
  }

  /// Returns true when `stripped_line` (ANSI codes removed) should be shown.
  pub fn show(&mut self, stripped_line: &str) -> bool {
    let text = stripped_line.trim_end();
    match self.state {
      EchoState::BeforeEcho => {
        if line_matches_auto_command(text, &self.command) {
          self.advance(1);
        }
        false
      }
      EchoState::Echoing { next_line } => {
        // A continuation line's echo may carry a PS2 prompt ("> ", "quote> ") before the command.
        if text.ends_with(self.lines[next_line].as_str())
          || line_matches_auto_command(text, &self.command)
        {
          self.advance(next_line + 1);
          false
        } else {
          self.state = EchoState::Done;
          true
        }
      }
      EchoState::Done => true,
    }
  }

  fn advance(&mut self, next_line: usize) {
    self.state = if next_line >= self.lines.len() {
      EchoState::Done
    } else {
      EchoState::Echoing { next_line }
    };
  }
}

/// Returns every live process's (pid, ppid) pair, read from `ps` rather
/// than `/proc` so this works on both Linux and macOS.
#[cfg(unix)]
fn all_pid_ppid_pairs() -> Vec<(u32, u32)> {
  let Ok(output) = std::process::Command::new("ps")
    .args(["-e", "-o", "pid=,ppid="])
    .output()
  else {
    return Vec::new();
  };
  String::from_utf8_lossy(&output.stdout)
    .lines()
    .filter_map(|line| {
      let mut fields = line.split_whitespace();
      let pid = fields.next()?.parse().ok()?;
      let ppid = fields.next()?.parse().ok()?;
      Some((pid, ppid))
    })
    .collect()
}

/// Walks the process table for every descendant of `roots` (children,
/// grandchildren, ...), breadth-first. A shell under job control puts each
/// job it launches into its own new process group — the group a `setsid()`
/// session leader starts in does not propagate to what it forks — so
/// signaling a root's process group misses forked children entirely.
/// Walking parent/child links instead catches everything regardless of how
/// process groups were rearranged.
#[cfg(unix)]
fn descendant_pids(pairs: &[(u32, u32)], roots: &[u32]) -> Vec<u32> {
  let mut frontier = roots.to_vec();
  let mut descendants = Vec::new();
  while let Some(parent) = frontier.pop() {
    for &(pid, ppid) in pairs {
      if ppid == parent && !roots.contains(&pid) {
        descendants.push(pid);
        frontier.push(pid);
      }
    }
  }
  descendants
}

/// Terminates pty children's whole process trees, all at once: SIGTERM to
/// every descendant and child, plus SIGHUP to each child (the hangup a
/// closing terminal sends, which an interactive shell exits on while it
/// ignores SIGTERM), one short grace period shared by all, then SIGKILL for
/// whatever is still alive. Descendants are re-discovered after the grace
/// period (not just re-checked) since a still-alive process may itself
/// have forked more children in the meantime.
#[cfg(unix)]
fn terminate_process_trees(children: &mut [&mut Box<dyn Child + Send>]) {
  const GRACE_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);
  const GRACE_PERIOD: std::time::Duration = std::time::Duration::from_millis(200);

  fn signal_all(pids: &[u32], signal: libc::c_int) {
    for &pid in pids {
      // SAFETY: `kill` takes plain ints and touches no Rust memory. An exited pid only errors.
      unsafe {
        libc::kill(pid as libc::pid_t, signal);
      }
    }
  }

  fn any_alive(pids: &[u32]) -> bool {
    pids.iter().any(|&pid| {
      // SAFETY: signal 0 only checks existence; `kill` touches no Rust memory.
      unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    })
  }

  let roots: Vec<u32> = children.iter().filter_map(|c| c.process_id()).collect();
  if roots.is_empty() {
    return;
  }
  let descendants = descendant_pids(&all_pid_ppid_pairs(), &roots);
  signal_all(&descendants, libc::SIGTERM);
  signal_all(&roots, libc::SIGHUP);
  signal_all(&roots, libc::SIGTERM);

  let deadline = std::time::Instant::now() + GRACE_PERIOD;
  loop {
    let roots_done = children
      .iter_mut()
      .all(|child| matches!(child.try_wait(), Ok(Some(_)) | Err(_)));
    if roots_done && !any_alive(&descendants) {
      return;
    }
    if std::time::Instant::now() >= deadline {
      break;
    }
    thread::sleep(GRACE_POLL_INTERVAL);
  }

  signal_all(
    &descendant_pids(&all_pid_ppid_pairs(), &roots),
    libc::SIGKILL,
  );
  signal_all(&roots, libc::SIGKILL);
}

pub struct PtySession {
  generation: u64,
  /// Input for the session's writer thread (see [`spawn_writer`]).
  input: mpsc::Sender<Vec<u8>>,
  master: Box<dyn MasterPty + Send>,
  child: Box<dyn Child + Send>,
  auto_command: Arc<Mutex<Option<String>>>,
  /// Label of the Tauri window that opened this session, so a window's own
  /// teardown can close only its own PTYs (`close_all_for_window`) without
  /// touching another window's terminals. Not required to be set: sessions
  /// created without a caller-facing window (tests, and any future
  /// non-window caller) simply never match a window-scoped close.
  window_label: Option<String>,
}

/// Windows shells (PowerShell/cmd) submit a line on carriage return; a bare `\n`
/// with no preceding `\r` is inserted into PSReadLine's buffer instead of
/// submitting it, so callers on Windows never see command output. Insert the
/// missing `\r` before any bare `\n`, leaving existing `\r\n` untouched.
fn translate_line_endings_for_windows(data: &[u8]) -> Vec<u8> {
  let mut out = Vec::with_capacity(data.len());
  let mut prev = 0u8;
  for &b in data {
    if b == b'\n' && prev != b'\r' {
      out.push(b'\r');
    }
    out.push(b);
    prev = b;
  }
  out
}

/// Writes a session's input on a thread of its own. A program that stops
/// reading (a raw-mode TUI that is busy, a `sleep`) fills the PTY's input
/// queue, and a write past that point waits until the program reads again,
/// or forever if it exits first. Only this thread waits; whoever typed,
/// usually the UI thread, and every other session carry on.
fn spawn_writer(mut writer: Box<dyn Write + Send>, session_id: String) -> mpsc::Sender<Vec<u8>> {
  let (input, queued) = mpsc::channel::<Vec<u8>>();
  thread::spawn(move || {
    for data in queued {
      if let Err(error) = writer.write_all(&data).and_then(|()| writer.flush()) {
        tracing::debug!(%error, session_id, "PTY input write failed; the session ended");
        break;
      }
    }
  });
  input
}

impl PtySession {
  /// Queues `data` for the session's writer thread; never waits on the PTY.
  pub fn write(&self, data: &[u8]) -> std::io::Result<()> {
    let data = if cfg!(windows) {
      translate_line_endings_for_windows(data)
    } else {
      data.to_vec()
    };
    self.input.send(data).map_err(|e| {
      std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        format!("PTY writer stopped: {e}"),
      )
    })
  }

  pub fn resize(&mut self, rows: u16, cols: u16) -> std::io::Result<()> {
    self
      .master
      .resize(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
      })
      .map_err(std::io::Error::other)
  }

  fn shutdown(&mut self) -> Result<(), String> {
    // `child.kill()` alone orphans the shell's forks, so signal its whole process tree first.
    #[cfg(unix)]
    terminate_process_trees(&mut [&mut self.child]);
    self.reap()
  }

  /// Kills and waits for the child once its process tree was signaled.
  fn reap(&mut self) -> Result<(), String> {
    if let Err(err) = self.child.kill() {
      let err_text = err.to_string().to_lowercase();
      if !err_text.contains("no such process") && !err_text.contains("not found") {
        return Err(format!("Failed to kill PTY child: {err}"));
      }
    }

    if let Err(err) = self.child.wait() {
      let err_text = err.to_string().to_lowercase();
      if !err_text.contains("no child processes")
        && !err_text.contains("already")
        && !err_text.contains("not found")
      {
        return Err(format!("Failed to wait PTY child: {err}"));
      }
    }

    Ok(())
  }

  fn process_id(&self) -> Option<u32> {
    self.child.process_id()
  }
}

/// Shuts several sessions down together: one process-table read and one
/// grace period for all of them, not one each.
fn shutdown_all(mut sessions: Vec<PtySession>) {
  #[cfg(unix)]
  terminate_process_trees(
    &mut sessions
      .iter_mut()
      .map(|session| &mut session.child)
      .collect::<Vec<_>>(),
  );
  for session in &mut sessions {
    session.reap().best_effort();
  }
}

#[derive(Clone)]
pub struct PtyManager {
  sessions: Arc<Mutex<HashMap<String, PtySession>>>,
  creating: Arc<Mutex<HashSet<String>>>,
  next_generation: Arc<AtomicU64>,
}

impl PtyManager {
  #[expect(
    clippy::new_without_default,
    reason = "constructed once at startup; a Default impl would add nothing"
  )]
  pub fn new() -> Self {
    PtyManager {
      sessions: Arc::new(Mutex::new(HashMap::new())),
      creating: Arc::new(Mutex::new(HashSet::new())),
      next_generation: Arc::new(AtomicU64::new(1)),
    }
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  pub fn create_session(
    &self,
    session_id: String,
    window_label: Option<String>,
    working_dir: Option<String>,
    shell: Option<String>,
    shell_args: Vec<String>,
    initial_command: Option<String>,
    suppress_echo_for: Option<String>,
    callback: PtyOutput,
  ) -> Result<(), String> {
    {
      let mut creating = self.creating.lock_or_recover();
      if !creating.insert(session_id.clone()) {
        return Err(format!(
          "PTY session creation already in progress: {session_id}"
        ));
      }
    }
    let result = self.create_session_inner(
      session_id.clone(),
      window_label,
      working_dir,
      shell,
      shell_args,
      initial_command,
      suppress_echo_for,
      callback,
    );
    self.creating.lock_or_recover().remove(&session_id);
    result
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  fn create_session_inner(
    &self,
    session_id: String,
    window_label: Option<String>,
    working_dir: Option<String>,
    shell: Option<String>,
    shell_args: Vec<String>,
    initial_command: Option<String>,
    suppress_echo_for: Option<String>,
    callback: PtyOutput,
  ) -> Result<(), String> {
    let stale = {
      let mut sessions = self.sessions.lock_or_recover();
      match sessions.get_mut(&session_id) {
        Some(session) => match session.child.try_wait() {
          Ok(Some(_)) => sessions.remove(&session_id),
          Ok(None) => return Err(format!("PTY session already exists: {session_id}")),
          Err(error) => return Err(format!("Failed to inspect PTY child: {error}")),
        },
        None => None,
      }
    };
    if let Some(mut stale) = stale {
      stale.shutdown()?;
    }
    let pty_system = native_pty_system();

    let pair = pty_system
      .openpty(PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
      })
      .map_err(|e| e.to_string())?;

    let shell_cmd = shell.unwrap_or_else(|| {
      std::env::var("SHELL").unwrap_or_else(|error| {
        tracing::debug!(%error, "SHELL unusable; using the platform shell");
        if cfg!(windows) {
          "powershell.exe".to_string()
        } else {
          "/bin/bash".to_string()
        }
      })
    });

    let mut cmd = CommandBuilder::new(&shell_cmd);
    for arg in shell_args {
      cmd.arg(arg);
    }
    if let Some(dir) = working_dir {
      cmd.cwd(dir);
    }
    cmd.env("TERM", "xterm-256color");
    if let Some(lang) = default_locale(|name| std::env::var(name).ok()) {
      cmd.env("LANG", lang);
    }
    // Lets `treq send` target the terminal pane that spawned the command.
    cmd.env("TREQ_PTY_SESSION_ID", &session_id);

    // Set extended PATH so terminal can find jj, git, claude binaries
    cmd.env("PATH", crate::binary_paths::get_extended_path());

    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);

    let mut reader = match pair.master.try_clone_reader() {
      Ok(value) => value,
      Err(error) => {
        child.kill().best_effort();
        child.wait().best_effort();
        return Err(error.to_string());
      }
    };
    let writer = match pair.master.take_writer() {
      Ok(value) => value,
      Err(error) => {
        child.kill().best_effort();
        child.wait().best_effort();
        return Err(error.to_string());
      }
    };
    let master = pair.master;
    let input = spawn_writer(writer, session_id.clone());
    let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);

    let auto_command: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(suppress_echo_for));
    let auto_command_reader = auto_command.clone();

    // Store session with master for resizing
    {
      let mut sessions = self.sessions.lock_or_recover();
      sessions.insert(
        session_id.clone(),
        PtySession {
          generation,
          input,
          master,
          child,
          auto_command,
          window_label,
        },
      );
    }

    // Spawn reader thread
    let reader_sessions = self.sessions.clone();
    let reader_session_id = session_id.clone();
    thread::spawn(move || {
      let mut buffer = [0u8; 8192];
      let mut utf8_decoder = Utf8StreamDecoder::new();
      let mut line_buffer = String::new();
      let mut suppressed_tail = String::new();
      let mut echo_filter: Option<EchoFilter> = None;
      const MAX_FILTER_BUFFER: usize = 32 * 1024;

      loop {
        match reader.read(&mut buffer) {
          Ok(0) => {
            // EOF: flush any pending bytes
            {
              let data = utf8_decoder.finish();
              if !data.is_empty() {
                line_buffer.push_str(&data);
              }
            }
            // Flush remaining line buffer
            if !line_buffer.is_empty() {
              callback(line_buffer.as_bytes());
            }
            break;
          }
          Ok(n) => {
            // Unfiltered output passes through raw. The emulator handles a char split across reads.
            if !cfg!(windows)
              && !utf8_decoder.has_pending()
              && auto_command_reader.lock_or_recover().is_none()
            {
              callback(&buffer[..n]);
              continue;
            }
            let mut data = utf8_decoder.push(&buffer[..n]);
            if data.is_empty() {
              continue;
            }

            // ConPTY apps like PSReadLine block until a cursor-position query is answered.
            const CURSOR_POS_QUERY: &str = "\x1b[6n";
            if cfg!(windows) && data.contains(CURSOR_POS_QUERY) {
              let sessions = reader_sessions.lock_or_recover();
              if let Some(session) = sessions.get(&reader_session_id) {
                session.write(b"\x1b[1;1R").best_effort();
              }
              drop(sessions);
              data = data.replace(CURSOR_POS_QUERY, "");
              if data.is_empty() {
                continue;
              }
            }

            // Check if filtering is active
            let filter_cmd = {
              let guard = auto_command_reader.lock_or_recover();
              guard.clone()
            };

            let Some(filter_cmd) = filter_cmd else {
              // No filter active, pass through directly
              callback(data.as_bytes());
              continue;
            };
            let filter = match echo_filter.as_mut() {
              Some(filter) if filter.is_for(&filter_cmd) => filter,
              _ => echo_filter.insert(EchoFilter::new(&filter_cmd)),
            };

            // Filtering is active: buffer and process line by line
            line_buffer.push_str(&data);
            if !filter.seen_echo() {
              suppressed_tail.push_str(&data);
              if suppressed_tail.len() > MAX_FILTER_BUFFER {
                let start = suppressed_tail.len() - MAX_FILTER_BUFFER;
                let start = suppressed_tail.ceil_char_boundary(start);
                callback(suppressed_tail.split_off(start).as_bytes());
                suppressed_tail.clear();
                line_buffer.clear();
                *auto_command_reader.lock_or_recover() = None;
                echo_filter = None;
                continue;
              }
            }

            while let Some(newline_pos) = line_buffer.find('\n') {
              let line: String = line_buffer.drain(..=newline_pos).collect();

              if filter.show(&strip_ansi_codes(&line)) {
                callback(line.as_bytes());
              }
              if filter.seen_echo() {
                suppressed_tail.clear();
              }

              if filter.is_done() {
                *auto_command_reader.lock_or_recover() = None;
                if !line_buffer.is_empty() {
                  callback(std::mem::take(&mut line_buffer).as_bytes());
                }
                break;
              }
            }
            if echo_filter.as_ref().is_some_and(EchoFilter::is_done) {
              echo_filter = None;
            }
          }
          Err(_) => break,
        }
      }
      let removed = {
        let mut sessions = reader_sessions.lock_or_recover();
        if sessions.get(&reader_session_id).map(|s| s.generation) == Some(generation) {
          sessions.remove(&reader_session_id)
        } else {
          None
        }
      };
      if let Some(mut session) = removed {
        session.shutdown().best_effort();
      }
    });

    if let Some(command) = initial_command {
      let manager = self.clone();
      let initial_session_id = session_id;
      thread::spawn(move || {
        thread::sleep(std::time::Duration::from_millis(100));
        manager
          .write_to_generation(&initial_session_id, generation, &format!("{command}\n"))
          .ignore_closed();
      });
    }

    Ok(())
  }

  fn write_to_generation(
    &self,
    session_id: &str,
    generation: u64,
    data: &str,
  ) -> Result<(), String> {
    let sessions = self.sessions.lock_or_recover();
    match sessions.get(session_id) {
      Some(session) if session.generation == generation => {
        session.write(data.as_bytes()).map_err(|e| e.to_string())
      }
      _ => Err("Session not found".to_string()),
    }
  }

  /// Queues `data` as the session's input. It returns before the program
  /// reads it, so a program that never reads cannot hold up the caller.
  pub fn write_to_session(&self, session_id: &str, data: &str) -> Result<(), String> {
    let sessions = self.sessions.lock_or_recover();
    if let Some(session) = sessions.get(session_id) {
      session.write(data.as_bytes()).map_err(|e| e.to_string())
    } else {
      Err("Session not found".to_string())
    }
  }

  pub fn resize_session(&self, session_id: &str, rows: u16, cols: u16) -> Result<(), String> {
    let mut sessions = self.sessions.lock_or_recover();
    if let Some(session) = sessions.get_mut(session_id) {
      session.resize(rows, cols).map_err(|e| e.to_string())
    } else {
      Err("Session not found".to_string())
    }
  }

  pub fn close_session(&self, session_id: &str) -> Result<(), String> {
    let mut session = {
      let mut sessions = self.sessions.lock_or_recover();
      sessions.remove(session_id)
    };

    if let Some(ref mut session) = session {
      session.shutdown()?;
    }

    Ok(())
  }

  /// Terminates every live session. Used for application-exit cleanup, so
  /// PTY children (and their reader threads) don't outlive the Tauri
  /// backend when a window closes without going through `pty_close` first
  /// (dashboard teardown, native "Close Window", full app quit).
  pub fn close_all(&self) {
    let drained: Vec<PtySession> = {
      let mut sessions = self.sessions.lock_or_recover();
      sessions.drain().map(|(_, session)| session).collect()
    };
    shutdown_all(drained);
  }

  /// Terminates every session opened by the given window, leaving other
  /// windows' sessions untouched. Sessions created with no window label
  /// (tests, or any caller outside the normal Tauri command path) never
  /// match and are never closed by this.
  pub fn close_all_for_window(&self, window_label: &str) {
    let drained: Vec<PtySession> = {
      let mut sessions = self.sessions.lock_or_recover();
      #[expect(
        clippy::needless_collect,
        reason = "ends the shared borrow before removing"
      )]
      let ids: Vec<String> = sessions
        .iter()
        .filter(|(_, session)| session.window_label.as_deref() == Some(window_label))
        .map(|(id, _)| id.clone())
        .collect();
      ids
        .into_iter()
        .filter_map(|id| sessions.remove(&id))
        .collect()
    };
    shutdown_all(drained);
  }

  pub fn set_auto_command(&self, session_id: &str, command: &str) -> Result<(), String> {
    let sessions = self.sessions.lock_or_recover();
    if let Some(session) = sessions.get(session_id) {
      let mut guard = session.auto_command.lock_or_recover();
      *guard = Some(command.to_string());
      Ok(())
    } else {
      Err("Session not found".to_string())
    }
  }

  /// Whether a command the shell started holds the terminal: its
  /// foreground process group is not the shell's. `None` for no session, or
  /// where the platform cannot tell.
  pub fn runs_command(&self, session_id: &str) -> Option<bool> {
    #[cfg(unix)]
    {
      let sessions = self.sessions.lock_or_recover();
      let session = sessions.get(session_id)?;
      let shell = session.child.process_id()?;
      let foreground = session.master.process_group_leader()?;
      Some(foreground as u32 != shell)
    }
    #[cfg(not(unix))]
    {
      let _ = session_id;
      None
    }
  }

  pub fn session_exists(&self, session_id: &str) -> bool {
    let stale = {
      let mut sessions = self.sessions.lock_or_recover();
      match sessions.get_mut(session_id) {
        Some(session) => match session.child.try_wait() {
          Ok(None) => return true,
          Ok(Some(_)) | Err(_) => sessions.remove(session_id),
        },
        None => None,
      }
    };
    if let Some(mut session) = stale {
      session.shutdown().best_effort();
    }
    false
  }

  #[doc(hidden)]
  pub fn session_process_id(&self, session_id: &str) -> Option<u32> {
    let sessions = self.sessions.lock_or_recover();
    sessions
      .get(session_id)
      .and_then(|session| session.process_id())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::atomic::AtomicBool;
  use std::sync::mpsc;
  use std::time::{Duration, Instant};

  fn shell() -> Option<String> {
    if cfg!(windows) {
      None
    } else {
      Some("/bin/sh".to_string())
    }
  }

  fn shown(filter: &mut EchoFilter, lines: &[&str]) -> Vec<String> {
    lines
      .iter()
      .filter(|line| filter.show(line))
      .map(|line| line.to_string())
      .collect()
  }

  #[test]
  fn defaults_locale_when_none_set() {
    assert_eq!(default_locale(|_| None), Some(UTF8_LOCALE));
    assert_eq!(default_locale(|_| Some(String::new())), Some(UTF8_LOCALE));
  }

  #[test]
  fn keeps_locale_when_any_set() {
    for set in ["LANG", "LC_ALL", "LC_CTYPE"] {
      let var = |name: &str| (name == set).then(|| "de_DE.UTF-8".to_string());
      assert_eq!(default_locale(var), None, "{set}");
    }
  }

  #[test]
  fn echo_filter_hides_the_prompt_and_echo_then_shows_everything() {
    let mut filter = EchoFilter::new("claude --permission-mode plan -- 'Rework the ranking'\r");
    let shown = shown(
      &mut filter,
      &[
        "$ ",
        "",
        "$ claude --permission-mode plan -- 'Rework the ranking'",
        "> Rework the ranking",
        "",
        "claude --permission-mode plan -- 'Rework the ranking'",
      ],
    );
    assert_eq!(
      shown,
      [
        "> Rework the ranking",
        "",
        "claude --permission-mode plan -- 'Rework the ranking'"
      ]
    );
    assert!(filter.is_done());
  }

  #[test]
  fn echo_filter_hides_each_continuation_line_of_a_multiline_command() {
    let mut filter =
      EchoFilter::new("claude --model=opus -- 'Rework it\n\nLinear issue ENG-101'\r");
    let shown = shown(
      &mut filter,
      &[
        "% claude --model=opus -- 'Rework it",
        "quote> ",
        "quote> Linear issue ENG-101'",
        "Welcome",
      ],
    );
    assert_eq!(shown, ["Welcome"]);
  }

  #[test]
  fn echo_filter_ends_when_the_echo_stops_matching() {
    let mut filter = EchoFilter::new("claude --model=opus -- 'first line\nsecond line'");
    assert!(!filter.show("$ claude --model=opus -- 'first line"));
    assert!(filter.show("error: unterminated quote"));
    assert!(filter.is_done());
  }

  #[test]
  fn echo_filter_knows_which_command_it_was_built_for() {
    let filter = EchoFilter::new("claude --model=opus\r");
    assert!(filter.is_for("claude --model=opus"));
    assert!(!filter.is_for("codex"));
  }

  #[test]
  fn utf8_stream_decoder_preserves_characters_split_across_chunks() {
    let mut decoder = Utf8StreamDecoder::new();
    let separator = "⎯".as_bytes();

    assert_eq!(decoder.push(&separator[..1]), "");
    assert_eq!(decoder.push(&separator[1..2]), "");
    assert_eq!(decoder.push(&separator[2..]), "⎯");
    assert_eq!(decoder.finish(), "");
  }

  #[test]
  fn utf8_stream_decoder_recovers_after_invalid_bytes() {
    let mut decoder = Utf8StreamDecoder::new();

    assert_eq!(decoder.push(&[b'a', 0xff, b'b']), "a�b");
    assert_eq!(decoder.push("⎯".as_bytes()), "⎯");
  }

  #[test]
  fn rejects_duplicate_live_session_id() {
    let manager = PtyManager::new();
    manager
      .create_session(
        "duplicate".into(),
        None,
        None,
        shell(),
        Vec::new(),
        None,
        None,
        Box::new(|_| {}),
      )
      .unwrap();

    let duplicate = manager.create_session(
      "duplicate".into(),
      None,
      None,
      shell(),
      Vec::new(),
      None,
      None,
      Box::new(|_| {}),
    );

    duplicate.unwrap_err();
    assert!(manager.session_exists("duplicate"));
    manager.close_session("duplicate").unwrap();
  }

  /// The foreground process tells whether the typed command started.
  #[cfg(unix)]
  #[test]
  fn runs_command_once_the_shell_hands_over_the_terminal() {
    let manager = PtyManager::new();
    let printed = Arc::new(AtomicBool::new(false));
    let shell_printed = printed.clone();
    manager
      .create_session(
        "fg".into(),
        None,
        None,
        shell(),
        vec!["-i".into()],
        None,
        None,
        Box::new(move |_| shell_printed.store(true, Ordering::SeqCst)),
      )
      .unwrap();
    // The prompt is the shell's first output.
    assert!(crate::test_repo::wait_until(Duration::from_secs(5), || {
      printed.load(Ordering::SeqCst)
    }));
    assert_eq!(manager.runs_command("fg"), Some(false));

    manager.write_to_session("fg", "sleep 5\r").unwrap();
    crate::test_repo::wait_until(Duration::from_secs(5), || {
      manager.runs_command("fg") == Some(true)
    });
    assert_eq!(manager.runs_command("fg"), Some(true));
    assert_eq!(manager.runs_command("missing"), None);
    manager.close_session("fg").unwrap();
  }

  /// A program in raw mode that stops reading fills the PTY's input queue,
  /// and a write past that point waits until it reads again (or forever,
  /// if it exits first). Typing must not wait with it.
  #[cfg(unix)]
  #[test]
  fn write_returns_while_the_program_does_not_read() {
    let manager = PtyManager::new();
    let (ready_tx, ready_rx) = mpsc::channel();
    let ready = Mutex::new(Some(ready_tx));
    let seen = Mutex::new(String::new());
    manager
      .create_session(
        "not-reading".into(),
        None,
        None,
        shell(),
        vec!["-c".into(), "stty raw -echo; echo ready; sleep 30".into()],
        None,
        None,
        Box::new(move |chunk| {
          let mut seen = seen.lock_or_recover();
          seen.push_str(&String::from_utf8_lossy(chunk));
          if seen.contains("ready") {
            if let Some(tx) = ready.lock_or_recover().take() {
              let _ = tx.send(());
            }
          }
        }),
      )
      .unwrap();
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let (done_tx, done_rx) = mpsc::channel();
    let writer = manager.clone();
    thread::spawn(move || {
      let _ = done_tx.send(writer.write_to_session("not-reading", &"x".repeat(256 * 1024)));
    });
    let written = done_rx.recv_timeout(Duration::from_secs(2));
    assert!(
      matches!(written, Ok(Ok(()))),
      "write waited for the program to read: {written:?}"
    );
    assert!(manager.session_exists("not-reading"));
    manager.close_session("not-reading").unwrap();
  }

  #[test]
  fn removes_session_after_child_eof() {
    let manager = PtyManager::new();
    manager
      .create_session(
        "eof".into(),
        None,
        None,
        shell(),
        Vec::new(),
        Some("exit".into()),
        None,
        Box::new(|_| {}),
      )
      .unwrap();

    // PowerShell's cold start on CI Windows runners can exceed 2s before it handles "exit".
    let timeout = if cfg!(windows) {
      Duration::from_secs(30)
    } else {
      Duration::from_secs(2)
    };
    crate::test_repo::wait_until(timeout, || !manager.session_exists("eof"));
    assert!(!manager.session_exists("eof"));
  }

  #[test]
  fn close_all_terminates_every_session() {
    let manager = PtyManager::new();
    for id in ["close-all-a", "close-all-b"] {
      manager
        .create_session(
          id.into(),
          None,
          None,
          shell(),
          Vec::new(),
          None,
          None,
          Box::new(|_| {}),
        )
        .unwrap();
    }
    assert!(manager.session_exists("close-all-a"));
    assert!(manager.session_exists("close-all-b"));

    manager.close_all();

    assert!(!manager.session_exists("close-all-a"));
    assert!(!manager.session_exists("close-all-b"));
  }

  /// Interactive shells ignore SIGTERM, so closing them must not wait out
  /// a grace period for each one in turn.
  #[cfg(unix)]
  #[test]
  fn close_all_ends_many_interactive_shells_quickly() {
    let manager = PtyManager::new();
    let prompted = Arc::new(Mutex::new(HashSet::new()));
    let ids: Vec<String> = (0..6).map(|i| format!("close-many-{i}")).collect();
    for id in &ids {
      let (prompted, printed) = (prompted.clone(), id.clone());
      manager
        .create_session(
          id.clone(),
          None,
          None,
          shell(),
          vec!["-i".into()],
          None,
          None,
          Box::new(move |_| {
            prompted.lock_or_recover().insert(printed.clone());
          }),
        )
        .unwrap();
    }
    // A shell ignores SIGTERM from the moment it prints its prompt.
    assert!(crate::test_repo::wait_until(Duration::from_secs(5), || {
      prompted.lock_or_recover().len() == ids.len()
    }));

    let started = Instant::now();
    manager.close_all();
    let elapsed = started.elapsed();

    assert!(
      elapsed < Duration::from_millis(400),
      "closing {} shells took {elapsed:?}",
      ids.len()
    );
    for id in &ids {
      assert!(!manager.session_exists(id));
    }
  }

  #[test]
  fn close_all_for_window_only_closes_that_windows_sessions() {
    let manager = PtyManager::new();
    manager
      .create_session(
        "win-a-1".into(),
        Some("window-a".into()),
        None,
        shell(),
        Vec::new(),
        None,
        None,
        Box::new(|_| {}),
      )
      .unwrap();
    manager
      .create_session(
        "win-b-1".into(),
        Some("window-b".into()),
        None,
        shell(),
        Vec::new(),
        None,
        None,
        Box::new(|_| {}),
      )
      .unwrap();
    manager
      .create_session(
        "no-window".into(),
        None,
        None,
        shell(),
        Vec::new(),
        None,
        None,
        Box::new(|_| {}),
      )
      .unwrap();

    manager.close_all_for_window("window-a");

    assert!(!manager.session_exists("win-a-1"));
    assert!(manager.session_exists("win-b-1"));
    assert!(manager.session_exists("no-window"));

    manager.close_session("win-b-1").unwrap();
    manager.close_session("no-window").unwrap();
  }

  #[cfg(unix)]
  #[test]
  fn close_session_terminates_background_descendants() {
    let manager = PtyManager::new();
    let (tx, rx) = mpsc::channel::<String>();
    manager
      .create_session(
        "descendant".into(),
        None,
        None,
        shell(),
        Vec::new(),
        // Background a grandchild and print its pid so the test can confirm close kills it too.
        Some("sleep 30 & echo GRANDCHILD_PID:$!".into()),
        None,
        Box::new(move |chunk| {
          let _ = tx.send(String::from_utf8_lossy(chunk).into_owned());
        }),
      )
      .unwrap();

    // Accumulate output: the marker can split across reads, and its unexpanded echo comes first.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut output = String::new();
    let mut grandchild_pid: Option<i32> = None;
    while grandchild_pid.is_none() && Instant::now() < deadline {
      if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) {
        output.push_str(&chunk);
        grandchild_pid = output
          .split("GRANDCHILD_PID:")
          .skip(1)
          .find_map(|rest| rest.split_whitespace().next().and_then(|s| s.parse().ok()));
      }
    }
    let grandchild_pid = grandchild_pid.expect("shell printed its background pid");

    // SAFETY: signal 0 only checks existence; `kill` touches no Rust memory.
    assert_eq!(unsafe { libc::kill(grandchild_pid, 0) }, 0);

    manager.close_session("descendant").unwrap();

    let gone = crate::test_repo::wait_until(Duration::from_secs(2), || {
      // SAFETY: signal 0 only checks existence; `kill` touches no Rust memory.
      let status = unsafe { libc::kill(grandchild_pid, 0) };
      status != 0
    });
    assert!(
      gone,
      "background descendant {grandchild_pid} survived session close"
    );
  }

  #[test]
  fn schedules_initial_command_without_blocking_creation() {
    let manager = PtyManager::new();
    // Resolve the cached login-shell PATH first; the app warms it at startup.
    crate::binary_paths::get_extended_path();
    let started = Instant::now();
    manager
      .create_session(
        "prompt".into(),
        None,
        None,
        shell(),
        Vec::new(),
        Some("printf ready".into()),
        None,
        Box::new(|_| {}),
      )
      .unwrap();
    assert!(started.elapsed() < Duration::from_millis(50));
    manager.close_session("prompt").unwrap();
  }

  #[test]
  fn echo_suppression_releases_output_after_bounded_buffer() {
    let manager = PtyManager::new();
    let (tx, rx) = mpsc::channel();
    // >32KB of filler hits the MAX_FILTER_BUFFER release path. PowerShell has no `yes` or `head`.
    let command = if cfg!(windows) {
      // Many small writes flush through ConPTY more reliably than one long line held by line-wrap.
      "for($i=0;$i -lt 1000;$i++){Write-Output ('x' * 50)}".to_string()
    } else {
      "yes x | head -c 40000".to_string()
    };
    manager
      .create_session(
        "bounded-filter".into(),
        None,
        None,
        shell(),
        Vec::new(),
        Some(command),
        Some("echo-that-will-never-appear-0123456789".into()),
        Box::new(move |chunk| {
          let _ = tx.send(String::from_utf8_lossy(chunk).into_owned());
        }),
      )
      .unwrap();

    // Windows CI runs ~300 contending tests plus PowerShell's slow cold start, so allow more time.
    let timeout = if cfg!(windows) {
      Duration::from_secs(30)
    } else {
      Duration::from_secs(2)
    };
    rx.recv_timeout(timeout).unwrap();
    manager.close_session("bounded-filter").unwrap();
  }
}
