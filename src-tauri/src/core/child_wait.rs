//! Waits for a child process to exit without a fixed poll interval.
//!
//! The standard library cannot wait for a child with a timeout, so callers
//! poll `try_wait`. A fixed 50 ms nap adds up to 50 ms to every call, and
//! callers such as the PR status poller run `gh` many times in a row. Here
//! the wait wakes when one of the child's output pipes closes, which happens
//! as it exits, and otherwise polls with a nap that starts at 1 ms and
//! doubles up to 50 ms.

use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const FIRST_NAP: Duration = Duration::from_millis(1);
const LONGEST_NAP: Duration = Duration::from_millis(50);

/// Waits for `child` to exit, or for `deadline`, whichever comes first.
/// Returns `None` at the deadline, with the child still running.
///
/// `pipe_closed` receives one message each time a reader of the child's
/// output reaches end of file. `open_pipes` counts the readers that have
/// not sent one yet; the wait lowers it for each message it takes, so the
/// caller knows how many are still reading. A child whose pipes stay open
/// after it exits, because a background job it started holds them, is
/// still noticed by the poll.
pub(crate) fn wait_until(
  child: &mut Child,
  deadline: Instant,
  pipe_closed: &Receiver<()>,
  open_pipes: &mut usize,
) -> std::io::Result<Option<ExitStatus>> {
  let mut nap = FIRST_NAP;
  loop {
    if let Some(status) = child.try_wait()? {
      return Ok(Some(status));
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Ok(None);
    }
    let this_nap = nap.min(left);
    if *open_pipes == 0 {
      std::thread::sleep(this_nap);
    } else {
      match pipe_closed.recv_timeout(this_nap) {
        // A pipe closed, so the child is exiting: look again at once.
        Ok(()) => {
          *open_pipes -= 1;
          nap = FIRST_NAP;
          continue;
        }
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => *open_pipes = 0,
      }
    }
    nap = (nap * 2).min(LONGEST_NAP);
  }
}
