//! A repository's Linear API key, kept in the OS keychain where there is
//! one. The repo setting is the fallback, as for the Supabase session
//! ([`super::session_secrets`]), and a key an older build saved there moves
//! into the keychain the first time it is read.

use super::session_secrets::Secret;
use crate::db::Database;

/// The repo setting the key falls back to.
pub const SETTING: &str = "linear_api_key";

/// The key `repo_path` uses, trimmed; `None` when it has none.
pub fn load(db: &Database, repo_path: &str) -> Result<Option<String>, String> {
  load_with(db, repo_path, keychain(repo_path).as_deref())
}

/// Saves `key` for `repo_path`; an empty key removes it.
pub fn save(db: &Database, repo_path: &str, key: &str) -> Result<(), String> {
  save_with(db, repo_path, key, keychain(repo_path).as_deref())
}

fn load_with(
  db: &Database,
  repo_path: &str,
  secret: Option<&dyn Secret>,
) -> Result<Option<String>, String> {
  let stored = crate::tracker::read_setting(db, repo_path, SETTING)?;
  let Some(secret) = secret else {
    return Ok(stored);
  };
  match secret.get() {
    Ok(Some(key)) if !key.trim().is_empty() => Ok(Some(key.trim().to_string())),
    Ok(_) => {
      if let Some(key) = &stored {
        match secret.set(key) {
          Ok(()) => clear(db, repo_path)?,
          Err(error) => log::warn!("moving the Linear API key into the keychain: {error}"),
        }
      }
      Ok(stored)
    }
    // Every read fails on a machine without a keychain: no warning each time.
    Err(error) => {
      log::debug!("reading the Linear API key from the keychain: {error}");
      Ok(stored)
    }
  }
}

fn save_with(
  db: &Database,
  repo_path: &str,
  key: &str,
  secret: Option<&dyn Secret>,
) -> Result<(), String> {
  let key = key.trim();
  if let Some(secret) = secret {
    let saved = if key.is_empty() {
      secret.delete()
    } else {
      secret.set(key)
    };
    match saved {
      Ok(()) => return clear(db, repo_path),
      Err(error) => log::warn!("saving the Linear API key to the keychain: {error}"),
    }
  }
  db.set_repo_setting(repo_path, SETTING, key)
    .map_err(|e| e.to_string())
}

/// Drops the database copy, so the key lives in one place only.
fn clear(db: &Database, repo_path: &str) -> Result<(), String> {
  db.set_repo_setting(repo_path, SETTING, "")
    .map_err(|e| e.to_string())
}

/// The keychain entry of `repo_path`'s key, under the app's identifier as
/// the session's is. Tests never reach the real keychain.
fn keychain(repo_path: &str) -> Option<Box<dyn Secret>> {
  #[cfg(all(feature = "gui", desktop, not(test)))]
  match super::session_secrets::KeyringSecret::new("com.treq", &format!("{SETTING}:{repo_path}")) {
    Ok(secret) => return Some(Box::new(secret)),
    Err(error) => log::warn!("opening the keychain: {error}"),
  }
  let _ = repo_path;
  None
}

#[cfg(test)]
mod tests {
  use std::sync::Mutex;

  use super::*;

  /// A keychain in memory; `broken` fails every call, as on a machine
  /// without one.
  #[derive(Default)]
  struct MemorySecret {
    value: Mutex<Option<String>>,
    broken: bool,
  }

  impl Secret for MemorySecret {
    fn get(&self) -> Result<Option<String>, String> {
      if self.broken {
        return Err("no keychain".into());
      }
      Ok(self.value.lock().unwrap().clone())
    }
    fn set(&self, value: &str) -> Result<(), String> {
      if self.broken {
        return Err("no keychain".into());
      }
      *self.value.lock().unwrap() = Some(value.to_string());
      Ok(())
    }
    fn delete(&self) -> Result<(), String> {
      if self.broken {
        return Err("no keychain".into());
      }
      *self.value.lock().unwrap() = None;
      Ok(())
    }
  }

  fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("treq.db")).unwrap();
    db.init().unwrap();
    (dir, db)
  }

  fn in_db(db: &Database) -> Option<String> {
    crate::tracker::read_setting(db, "/repo", SETTING).unwrap()
  }

  #[test]
  fn keeps_the_key_in_the_keychain_not_the_database() {
    let (_dir, db) = db();
    let secret = MemorySecret::default();
    save_with(&db, "/repo", "lin_api_1", Some(&secret)).unwrap();
    assert_eq!(secret.value.lock().unwrap().as_deref(), Some("lin_api_1"));
    assert_eq!(in_db(&db), None);
    assert_eq!(
      load_with(&db, "/repo", Some(&secret)).unwrap().as_deref(),
      Some("lin_api_1")
    );
    save_with(&db, "/repo", "", Some(&secret)).unwrap();
    assert_eq!(*secret.value.lock().unwrap(), None);
    assert_eq!(load_with(&db, "/repo", Some(&secret)).unwrap(), None);
  }

  #[test]
  fn moves_a_key_an_older_build_saved_into_the_keychain() {
    let (_dir, db) = db();
    db.set_repo_setting("/repo", SETTING, "lin_api_old")
      .unwrap();
    let secret = MemorySecret::default();
    assert_eq!(
      load_with(&db, "/repo", Some(&secret)).unwrap().as_deref(),
      Some("lin_api_old")
    );
    assert_eq!(secret.value.lock().unwrap().as_deref(), Some("lin_api_old"));
    assert_eq!(in_db(&db), None);
  }

  #[test]
  fn falls_back_to_the_database_without_a_keychain() {
    let (_dir, db) = db();
    let broken = MemorySecret {
      broken: true,
      ..Default::default()
    };
    save_with(&db, "/repo", "lin_api_1", Some(&broken)).unwrap();
    assert_eq!(in_db(&db).as_deref(), Some("lin_api_1"));
    assert_eq!(
      load_with(&db, "/repo", Some(&broken)).unwrap().as_deref(),
      Some("lin_api_1")
    );
    save_with(&db, "/repo", "lin_api_2", None).unwrap();
    assert_eq!(
      load_with(&db, "/repo", None).unwrap().as_deref(),
      Some("lin_api_2")
    );
  }
}
