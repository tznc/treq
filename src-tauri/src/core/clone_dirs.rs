//! Copy-on-write clones of ignored folders (`node_modules`, `target`) from the
//! home repo into a new workspace. The copies share disk blocks until either
//! side writes to them.
//!
//! Also the file clone that `clone_tracked_files` checks workspaces out with.
//!
//! A folder that can't be cloned is skipped rather than copied byte by byte:
//! these folders can be gigabytes.

#[cfg(any(all(test, unix), target_os = "linux"))]
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

/// The repo setting holding the folders, one repo-relative path per line.
pub const CLONED_DIRS_SETTING: &str = "cloned_dirs";
/// The repo setting (`"true"` or `"false"`) that clones unchanged tracked files.
pub const CLONE_TRACKED_FILES_SETTING: &str = "clone_tracked_files";

/// Whether the repo's workspaces clone tracked files from the home repo.
pub fn clones_tracked_files(repo: &str) -> bool {
  repo_setting(repo, CLONE_TRACKED_FILES_SETTING).as_deref() == Some("true")
}

fn repo_setting(repo: &str, key: &str) -> Option<String> {
  let path = super::resolve_app_db_path(repo);
  if !path.exists() {
    return None;
  }
  crate::db::Database::new(path)
    .and_then(|db| db.get_repo_setting(repo, key))
    .unwrap_or_else(|error| {
      tracing::warn!(%error, key, "could not read a clone setting");
      None
    })
}

/// Clones the folders the repo's `cloned_dirs` setting names.
pub fn clone_configured_dirs(repo: &Path, workspace: &Path) {
  clone_dirs(repo, workspace, &configured_dirs(repo), clone_dir);
}

fn configured_dirs(repo: &Path) -> Vec<String> {
  let raw = repo_setting(&repo.to_string_lossy(), CLONED_DIRS_SETTING);
  super::parse_included_copy_files(raw.as_deref()).unwrap_or_default()
}

fn clone_dirs(
  repo: &Path,
  workspace: &Path,
  dirs: &[String],
  clone: impl Fn(&Path, &Path) -> io::Result<()>,
) {
  for dir in dirs {
    let Some(relative) = cloneable_path(dir) else {
      tracing::warn!(dir, "not cloning a path outside the repo's own folders");
      continue;
    };
    let (source, dest) = (repo.join(&relative), workspace.join(&relative));
    // A link is left to the symlink option; a path already in the workspace wins.
    if !source.symlink_metadata().is_ok_and(|m| m.is_dir()) || dest.symlink_metadata().is_ok() {
      continue;
    }
    let made_parent = dest.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(error) = made_parent.and_then(|()| clone(&source, &dest)) {
      tracing::warn!(%error, dir, "could not clone folder into the workspace; skipped it");
    }
  }
}

/// `dir` as a path below the repo, or `None` when it leaves the repo or holds
/// its metadata (`.treq` also holds the workspaces themselves).
fn cloneable_path(dir: &str) -> Option<PathBuf> {
  let path = Path::new(dir);
  let first = path.components().next()?;
  let inside = path.components().all(|c| matches!(c, Component::Normal(_)));
  let metadata = [".git", ".jj", ".treq"]
    .iter()
    .any(|name| first.as_os_str().eq_ignore_ascii_case(name));
  (inside && !metadata).then(|| path.components().collect())
}

/// Clones one file to `dest`, which must not exist, keeping its mode and mtime.
#[cfg(target_os = "macos")]
pub fn clone_file(source: &Path, dest: &Path) -> io::Result<()> {
  clone_dir(source, dest)
}

#[cfg(target_os = "linux")]
pub fn clone_file(source: &Path, dest: &Path) -> io::Result<()> {
  fill_file(source, dest, &reflink)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn clone_file(_source: &Path, _dest: &Path) -> io::Result<()> {
  Err(io::ErrorKind::Unsupported.into())
}

/// Clones the folder in one call; APFS shares every file below it.
#[cfg(target_os = "macos")]
pub fn clone_dir(source: &Path, dest: &Path) -> io::Result<()> {
  use std::{ffi::CString, os::unix::ffi::OsStrExt};
  /// From `<sys/clonefile.h>`; libc doesn't export it.
  const CLONE_NOFOLLOW: u32 = 1;
  let source = CString::new(source.as_os_str().as_bytes())?;
  let dest = CString::new(dest.as_os_str().as_bytes())?;
  // SAFETY: both pointers come from CStrings that outlive the call.
  match unsafe { libc::clonefile(source.as_ptr(), dest.as_ptr(), CLONE_NOFOLLOW) } {
    0 => Ok(()),
    _ => Err(io::Error::last_os_error()),
  }
}

/// Clones the folder file by file: Linux has no call for a whole folder.
#[cfg(target_os = "linux")]
pub fn clone_dir(source: &Path, dest: &Path) -> io::Result<()> {
  clone_tree(source, dest, &reflink)
}

#[cfg(target_os = "linux")]
fn reflink(from: &File, to: &File) -> io::Result<()> {
  use std::os::fd::AsRawFd;
  // SAFETY: both descriptors stay open for the call.
  match unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE as _, from.as_raw_fd()) } {
    0 => Ok(()),
    _ => Err(io::Error::last_os_error()),
  }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn clone_dir(_source: &Path, _dest: &Path) -> io::Result<()> {
  Err(io::ErrorKind::Unsupported.into())
}

/// Recreates `source` at `dest`, which must not exist, filling each file with
/// `clone_file`. Removes `dest` again on failure.
#[cfg(any(all(test, unix), target_os = "linux"))]
fn clone_tree(
  source: &Path,
  dest: &Path,
  clone_file: &impl Fn(&File, &File) -> io::Result<()>,
) -> io::Result<()> {
  fs::create_dir(dest)?;
  clone_entries(source, dest, clone_file).inspect_err(|_| {
    if let Err(error) = fs::remove_dir_all(dest) {
      tracing::warn!(%error, dest = %dest.display(), "could not remove a partial clone");
    }
  })
}

#[cfg(any(all(test, unix), target_os = "linux"))]
fn clone_entries(
  source: &Path,
  dest: &Path,
  clone_file: &impl Fn(&File, &File) -> io::Result<()>,
) -> io::Result<()> {
  for entry in fs::read_dir(source)? {
    let entry = entry?;
    let (from, to) = (entry.path(), dest.join(entry.file_name()));
    let kind = entry.file_type()?;
    if kind.is_symlink() {
      std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
    } else if kind.is_dir() {
      fs::create_dir(&to)?;
      clone_entries(&from, &to, clone_file)?;
    } else if kind.is_file() {
      fill_file(&from, &to, clone_file)?;
    }
  }
  Ok(())
}

#[cfg(any(all(test, unix), target_os = "linux"))]
fn fill_file(
  source: &Path,
  dest: &Path,
  clone_file: &impl Fn(&File, &File) -> io::Result<()>,
) -> io::Result<()> {
  let from = File::open(source)?;
  let metadata = from.metadata()?;
  let to = File::create_new(dest)?;
  clone_file(&from, &to)?;
  to.set_permissions(metadata.permissions())?;
  // Build tools compare modification times, so a new one forces a rebuild.
  to.set_modified(metadata.modified()?)
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
  use super::*;
  use std::cell::RefCell;
  use tempfile::TempDir;

  fn dirs(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
  }

  /// The folders `clone_dirs` asks to clone, relative to the repo.
  fn requested(home: &TempDir, workspace: &TempDir, names: &[&str]) -> Vec<PathBuf> {
    let seen = RefCell::new(Vec::new());
    clone_dirs(home.path(), workspace.path(), &dirs(names), |from, to| {
      let relative = from
        .strip_prefix(home.path())
        .expect("in the repo")
        .to_path_buf();
      assert_eq!(to, workspace.path().join(&relative));
      assert!(to.parent().is_some_and(Path::is_dir), "parent made first");
      seen.borrow_mut().push(relative);
      Ok(())
    });
    seen.into_inner()
  }

  #[test]
  fn clone_dirs_clones_named_folders_and_skips_the_rest() {
    let (home, workspace) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    for dir in ["node_modules", "web/node_modules", "present"] {
      fs::create_dir_all(home.path().join(dir)).unwrap();
    }
    fs::write(home.path().join("file"), "").unwrap();
    fs::create_dir(workspace.path().join("present")).unwrap();

    assert_eq!(
      requested(
        &home,
        &workspace,
        &[
          "node_modules/",
          "web/node_modules",
          "present",
          "file",
          "missing"
        ]
      ),
      [Path::new("node_modules"), Path::new("web/node_modules")]
    );
  }

  #[test]
  fn clone_dirs_refuses_paths_outside_the_repo_and_its_metadata() {
    let (home, workspace) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    for dir in [".git", ".jj", ".treq/workspaces", "src"] {
      fs::create_dir_all(home.path().join(dir)).unwrap();
    }
    let names = [
      ".",
      "..",
      "src/..",
      "/tmp",
      ".git",
      ".jj",
      ".treq",
      ".treq/workspaces",
    ];
    assert!(requested(&home, &workspace, &names).is_empty());
  }

  #[test]
  fn clone_dirs_goes_on_after_a_folder_fails() {
    let (home, workspace) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    fs::create_dir(home.path().join("a")).unwrap();
    fs::create_dir(home.path().join("b")).unwrap();
    let calls = RefCell::new(0);
    clone_dirs(home.path(), workspace.path(), &dirs(&["a", "b"]), |_, _| {
      *calls.borrow_mut() += 1;
      Err(io::ErrorKind::Unsupported.into())
    });
    assert_eq!(calls.into_inner(), 2);
  }

  /// Stands in for a reflink, which most test filesystems lack.
  fn byte_copy(mut from: &File, mut to: &File) -> io::Result<()> {
    io::copy(&mut from, &mut to).map(|_| ())
  }

  #[test]
  fn clone_tree_keeps_links_modes_and_modification_times() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = TempDir::new().unwrap();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    fs::create_dir_all(from.join("bin")).unwrap();
    fs::write(from.join("bin/tool"), "tool").unwrap();
    // A mode to keep, never run. ast-grep-ignore: no-fake-executables-rust-tests
    fs::set_permissions(from.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    // Cargo rebuilds a target whose files look newer than the last build.
    let built = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let tool = File::options()
      .write(true)
      .open(from.join("bin/tool"))
      .unwrap();
    tool.set_modified(built).unwrap();
    symlink("bin/tool", from.join("link")).unwrap();
    symlink("missing", from.join("dangling")).unwrap();

    clone_tree(&from, &to, &byte_copy).unwrap();

    let copied = fs::metadata(to.join("bin/tool")).unwrap();
    assert_eq!(copied.permissions().mode() & 0o777, 0o755);
    assert_eq!(copied.modified().unwrap(), built);
    assert_eq!(fs::read_to_string(to.join("bin/tool")).unwrap(), "tool");
    assert_eq!(
      fs::read_link(to.join("link")).unwrap(),
      Path::new("bin/tool")
    );
    assert_eq!(
      fs::read_link(to.join("dangling")).unwrap(),
      Path::new("missing")
    );
  }

  #[test]
  fn clone_tree_leaves_nothing_behind_when_a_file_cannot_be_cloned() {
    let dir = TempDir::new().unwrap();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    fs::create_dir_all(from.join("sub")).unwrap();
    fs::write(from.join("sub/file"), "x").unwrap();

    let result = clone_tree(&from, &to, &|_, _| Err(io::ErrorKind::Unsupported.into()));

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
    assert!(!to.exists());
  }

  #[test]
  fn configured_dirs_reads_one_folder_per_line() {
    let home = TempDir::new().unwrap();
    let repo = home.path().to_str().unwrap();
    let path = crate::core::resolve_app_db_path(repo);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = crate::db::Database::new(path).unwrap();
    db.init().unwrap();
    db.set_repo_setting(repo, CLONED_DIRS_SETTING, "node_modules\n\n target \n")
      .unwrap();
    assert_eq!(configured_dirs(home.path()), ["node_modules", "target"]);
  }
}
