//! Trust a new workspace's mise config when the home repo's is trusted.
//!
//! mise trusts config files by path, so each workspace's `mise.toml` starts
//! untrusted and tools fail until `mise trust` runs there. A copy of a config
//! the user already trusts in the home repo gets the same trust.

use std::path::Path;
use std::process::Command;

/// Config files mise asks to trust, relative to a project root.
const CONFIG_FILES: &[&str] = &[
  "mise.toml",
  ".mise.toml",
  "mise.local.toml",
  ".mise.local.toml",
  ".config/mise.toml",
  ".config/mise/config.toml",
  ".mise/config.toml",
];

/// Runs `mise trust` on each config in `workspace` whose home-repo copy is
/// trusted. Returns the configs it trusted.
pub fn trust_workspace_configs(mise: &str, home: &Path, workspace: &Path) -> Vec<String> {
  let trusted_in_home = home_trust_status(mise, home);
  CONFIG_FILES
    .iter()
    .filter(|name| workspace.join(name).is_file())
    .filter(|name| {
      let home_config = home.join(name);
      trusted_in_home
        .iter()
        .any(|path| same_file(path, &home_config))
    })
    .filter(|name| {
      Command::new(mise)
        .arg("trust")
        .arg(workspace.join(name))
        .current_dir(workspace)
        .output()
        .is_ok_and(|output| output.status.success())
    })
    .map(|name| name.to_string())
    .collect()
}

/// Paths `mise trust --show` lists as trusted from `home`. Its lines read
/// `<path>: trusted` or `<path>: untrusted`, with `~` for the home directory.
fn home_trust_status(mise: &str, home: &Path) -> Vec<String> {
  let Ok(output) = Command::new(mise)
    .args(["trust", "--show"])
    .current_dir(home)
    .output()
  else {
    return Vec::new();
  };
  String::from_utf8_lossy(&output.stdout)
    .lines()
    .filter_map(|line| line.rsplit_once(": "))
    .filter(|(_, status)| status.trim() == "trusted")
    .map(|(path, _)| expand_home(path.trim()))
    .collect()
}

fn expand_home(path: &str) -> String {
  match (path.strip_prefix("~/"), std::env::var("HOME")) {
    (Some(rest), Ok(home)) => format!("{home}/{rest}"),
    _ => path.to_string(),
  }
}

fn same_file(listed: &str, config: &Path) -> bool {
  match (Path::new(listed).canonicalize(), config.canonicalize()) {
    (Ok(a), Ok(b)) => a == b,
    _ => Path::new(listed) == config,
  }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  /// A fake `mise` that reports `status` for the home config and logs `trust <path>` calls.
  fn fake_mise(dir: &Path, home_config: &Path, status: &str) -> String {
    let script = dir.join("mise");
    let log = dir.join("trusted.log");
    std::fs::write(
      &script,
      format!(
        "#!/bin/sh\nif [ \"$2\" = \"--show\" ]; then echo \"{}: {status}\"; else echo \"$2\" >> {}; fi\n",
        home_config.display(),
        log.display()
      ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script.to_string_lossy().into_owned()
  }

  fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let workspace = home.join(".treq/workspaces/1-feat");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(home.join("mise.toml"), "[tools]\n").unwrap();
    std::fs::write(workspace.join("mise.toml"), "[tools]\n").unwrap();
    (dir, home, workspace)
  }

  #[test]
  fn trusts_a_workspace_config_whose_home_copy_is_trusted() {
    let (dir, home, workspace) = setup();
    let mise = fake_mise(dir.path(), &home.join("mise.toml"), "trusted");

    let trusted = trust_workspace_configs(&mise, &home, &workspace);

    assert_eq!(trusted, vec!["mise.toml".to_string()]);
    let log = std::fs::read_to_string(dir.path().join("trusted.log")).unwrap();
    assert_eq!(log.trim(), workspace.join("mise.toml").to_string_lossy());
  }

  #[test]
  fn leaves_a_workspace_config_untrusted_when_home_is_untrusted() {
    let (dir, home, workspace) = setup();
    let mise = fake_mise(dir.path(), &home.join("mise.toml"), "untrusted");

    assert!(trust_workspace_configs(&mise, &home, &workspace).is_empty());
    assert!(!dir.path().join("trusted.log").exists());
  }
}
