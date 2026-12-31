//! Finds the scripts to run. The user's own, in the app data dir, always
//! run. A repository's run only once the user approved them, and an edit, a
//! pull or a merge that changes one asks again.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
  /// The file name, as logs and errors show it.
  pub name: String,
  pub source: String,
}

/// A repository's hook files and whether their contents are approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoHooks {
  pub scripts: Vec<Script>,
  pub digest: String,
  pub approved: bool,
}

pub fn repo_dir(repo: &str) -> PathBuf {
  Path::new(repo).join(".treq").join("hooks")
}

pub fn user_dir() -> Option<PathBuf> {
  crate::core::app_data_dir().map(|dir| dir.join("hooks"))
}

/// The `*.lua` files directly in `dir`, by name. None when it has none.
fn read_scripts(dir: &Path) -> Result<Vec<Script>, String> {
  let entries = match std::fs::read_dir(dir) {
    Ok(entries) => entries,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(e) => return Err(format!("Failed to read {}: {e}", dir.display())),
  };
  let mut scripts = Vec::new();
  for entry in entries {
    let path = entry.map_err(|e| e.to_string())?.path();
    if path.extension().is_none_or(|ext| ext != "lua") || !path.is_file() {
      continue;
    }
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
      continue;
    };
    let source = std::fs::read_to_string(&path)
      .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    scripts.push(Script { name, source });
  }
  scripts.sort_by(|a, b| a.name.cmp(&b.name));
  Ok(scripts)
}

/// Identifies the exact names and contents of `scripts`. Lengths go in too,
/// so text cannot move from one file to the next unnoticed.
fn digest(scripts: &[Script]) -> String {
  let mut hash = Sha256::new();
  for script in scripts {
    for part in [&script.name, &script.source] {
      hash.update((part.len() as u64).to_le_bytes());
      hash.update(part.as_bytes());
    }
  }
  hash
    .finalize()
    .iter()
    .map(|byte| format!("{byte:02x}"))
    .collect()
}

/// `source` with control and text-direction characters escaped, so a script
/// cannot hide code from the person reviewing it.
pub fn visible(source: &str) -> String {
  source
    .chars()
    .map(|c| match c {
      '\n' | '\t' => c.to_string(),
      '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' => {
        c.escape_unicode().to_string()
      }
      c if c.is_control() => c.escape_default().to_string(),
      c => c.to_string(),
    })
    .collect()
}

/// The user's own scripts, named `user/<file>`.
pub fn user_scripts() -> Result<Vec<Script>, String> {
  let mut scripts = user_dir().map_or_else(|| Ok(Vec::new()), |dir| read_scripts(&dir))?;
  for script in &mut scripts {
    script.name.insert_str(0, "user/");
  }
  Ok(scripts)
}

pub fn repo_hooks(repo: &str) -> Result<RepoHooks, String> {
  let scripts = read_scripts(&repo_dir(repo))?;
  let digest = digest(&scripts);
  let approved = !scripts.is_empty()
    && crate::local_db::approved_hooks_digest(repo)?.as_deref() == Some(digest.as_str());
  Ok(RepoHooks {
    scripts,
    digest,
    approved,
  })
}

/// Approves the hooks the user was shown as `digest`. Fails when the files
/// changed since.
pub fn approve(repo: &str, digest: &str) -> Result<(), String> {
  let hooks = repo_hooks(repo)?;
  if hooks.scripts.is_empty() {
    return Err("This repository has no hooks".into());
  }
  if hooks.digest != digest {
    return Err("The hooks changed since you reviewed them. Review them again.".into());
  }
  crate::local_db::approve_hooks_digest(repo, digest)
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn repo_with(files: &[(&str, &str)]) -> (TempDir, String) {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    std::fs::create_dir_all(repo_dir(&repo)).unwrap();
    for (name, source) in files {
      std::fs::write(repo_dir(&repo).join(name), source).unwrap();
    }
    (dir, repo)
  }

  #[test]
  fn reads_only_lua_files_in_name_order() {
    let (_dir, repo) = repo_with(&[("b.lua", "2"), ("a.lua", "1"), ("notes.md", "x")]);
    let names: Vec<String> = repo_hooks(&repo)
      .unwrap()
      .scripts
      .into_iter()
      .map(|s| s.name)
      .collect();
    assert_eq!(names, ["a.lua", "b.lua"]);
  }

  #[test]
  fn a_repo_without_hooks_is_never_approved() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    let hooks = repo_hooks(&repo).unwrap();
    assert!(hooks.scripts.is_empty() && !hooks.approved);
    approve(&repo, &hooks.digest).unwrap_err();
  }

  #[test]
  fn approval_lasts_until_a_hook_changes() {
    let (_dir, repo) = repo_with(&[("a.lua", "return 1")]);
    let before = repo_hooks(&repo).unwrap();
    assert!(!before.approved);
    approve(&repo, &before.digest).unwrap();
    assert!(repo_hooks(&repo).unwrap().approved);

    std::fs::write(repo_dir(&repo).join("a.lua"), "return 2").unwrap();
    assert!(!repo_hooks(&repo).unwrap().approved);
    let stale = approve(&repo, &before.digest).unwrap_err();
    assert!(stale.contains("changed since"), "{stale}");
  }

  #[test]
  fn adding_or_renaming_a_hook_needs_approval_again() {
    let (_dir, repo) = repo_with(&[("a.lua", "return 1")]);
    approve(&repo, &repo_hooks(&repo).unwrap().digest).unwrap();
    std::fs::write(repo_dir(&repo).join("b.lua"), "").unwrap();
    assert!(!repo_hooks(&repo).unwrap().approved);
    std::fs::remove_file(repo_dir(&repo).join("b.lua")).unwrap();
    assert!(repo_hooks(&repo).unwrap().approved);
    std::fs::rename(repo_dir(&repo).join("a.lua"), repo_dir(&repo).join("c.lua")).unwrap();
    assert!(!repo_hooks(&repo).unwrap().approved);
  }

  #[test]
  fn text_moved_between_files_changes_the_digest() {
    let script = |name: &str, source: &str| Script {
      name: name.into(),
      source: source.into(),
    };
    assert_ne!(
      digest(&[script("a", "xy"), script("b", "z")]),
      digest(&[script("a", "x"), script("b", "yz")])
    );
  }
}
