//! The window's keyboard shortcuts (React's `useKeyboardShortcut` set): what
//! a key press asks of the app.

/// What a key press GPUI saw asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum AppShortcut {
  /// Cmd+K: the command palette.
  Palette,
  /// Another of Dashboard's shortcuts, as the key React's `KeyboardEvent`
  /// carries: "i", "n", "p", "N" (Ctrl+Shift+N, not on macOS) or "?".
  Key(&'static str),
}

/// Which of Dashboard's shortcuts a key press is. `secondary` is Cmd on
/// macOS and Ctrl elsewhere. `in_input` and `in_terminal` say where focus is:
/// as in React, "?" is typed into a text field or terminal, and Cmd+I goes
/// to the terminal.
pub fn app_shortcut(
  key: &str,
  key_char: Option<&str>,
  secondary: bool,
  shift: bool,
  alt: bool,
  in_input: bool,
  in_terminal: bool,
) -> Option<AppShortcut> {
  if alt {
    return None;
  }
  if !secondary {
    let typed = in_input || in_terminal;
    return (key_char == Some("?") && !typed).then_some(AppShortcut::Key("?"));
  }
  Some(match (key, shift) {
    ("k", false) => AppShortcut::Palette,
    ("i", false) if !in_terminal => AppShortcut::Key("i"),
    ("n", false) => AppShortcut::Key("n"),
    // New window. On macOS the File menu's accelerator takes it; elsewhere
    // the native menu never reaches a GPUI window.
    ("n", true) if !cfg!(target_os = "macos") => AppShortcut::Key("N"),
    ("p", false) => AppShortcut::Key("p"),
    _ => return None,
  })
}

/// Whether a key press archives the sidebar's selected workspaces:
/// Backspace with no modifier, outside a text field or terminal.
pub fn archives_selection(key: &str, modified: bool, in_input: bool, in_terminal: bool) -> bool {
  key == "backspace" && !modified && !in_input && !in_terminal
}

#[cfg(test)]
mod tests {
  use super::*;

  fn cmd(key: &str, shift: bool) -> Option<AppShortcut> {
    app_shortcut(key, None, true, shift, false, false, false)
  }

  #[test]
  fn cmd_shortcuts_reach_the_app() {
    assert_eq!(cmd("k", false), Some(AppShortcut::Palette));
    assert_eq!(cmd("i", false), Some(AppShortcut::Key("i")));
    assert_eq!(cmd("n", false), Some(AppShortcut::Key("n")));
    // On macOS File > New Window's accelerator takes Cmd+Shift+N; elsewhere
    // the native menu never reaches a GPUI window, so the app takes it.
    let new_window = (!cfg!(target_os = "macos")).then_some(AppShortcut::Key("N"));
    assert_eq!(cmd("n", true), new_window);
    assert_eq!(cmd("p", false), Some(AppShortcut::Key("p")));
    assert_eq!(cmd("c", false), None);
    assert_eq!(cmd("k", true), None);
    assert_eq!(
      app_shortcut("k", None, true, false, true, false, false),
      None
    );
  }

  #[test]
  fn cmd_shortcuts_work_in_a_text_field() {
    let in_input = |key, shift| app_shortcut(key, None, true, shift, false, true, false);
    assert_eq!(in_input("i", false), Some(AppShortcut::Key("i")));
    assert_eq!(in_input("n", false), Some(AppShortcut::Key("n")));
  }

  #[test]
  fn the_terminal_keeps_cmd_i_but_not_the_others() {
    let term = |key, shift| app_shortcut(key, None, true, shift, false, false, true);
    assert_eq!(term("i", false), None);
    assert_eq!(term("k", false), Some(AppShortcut::Palette));
    assert_eq!(term("n", false), Some(AppShortcut::Key("n")));
    assert_eq!(term("p", false), Some(AppShortcut::Key("p")));
  }

  #[test]
  fn backspace_archives_the_selection_outside_text() {
    assert!(archives_selection("backspace", false, false, false));
    assert!(!archives_selection("backspace", true, false, false));
    assert!(!archives_selection("backspace", false, true, false));
    assert!(!archives_selection("backspace", false, false, true));
    assert!(!archives_selection("delete", false, false, false));
  }

  #[test]
  fn question_mark_opens_the_reference_outside_text() {
    let q = |input, terminal| app_shortcut("/", Some("?"), false, true, false, input, terminal);
    assert_eq!(q(false, false), Some(AppShortcut::Key("?")));
    assert_eq!(q(true, false), None);
    assert_eq!(q(false, true), None);
    assert_eq!(
      app_shortcut("/", Some("/"), false, false, false, false, false),
      None
    );
    assert_eq!(
      app_shortcut("i", Some("i"), false, false, false, false, false),
      None
    );
  }
}
