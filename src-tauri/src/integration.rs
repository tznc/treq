//! GitHub tokens for agents in a cloud sandbox, through the
//! `integration-proxy` Edge Function.
//!
//! Machine setup writes `/etc/treq/integration.json` (placement id, proxy URL
//! and the placement's integration secret). From it the `treq github`
//! commands sign a short-lived request token, ask the proxy for installation
//! tokens for the repositories in hand, and cache them per repository until
//! shortly before they expire. The token format matches
//! `supabase/functions/integration-proxy/lib.ts`, which checks the same test
//! vector.

use std::{collections::HashMap, path::Path};

use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "/etc/treq/integration.json";

/// How long a signed request token lives; the proxy accepts at most 300s.
pub const REQUEST_TOKEN_TTL_SECS: u64 = 240;

/// A cached token is reused while it has at least this long left.
pub const REUSE_MARGIN_SECS: i64 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IntegrationConfig {
  pub placement_id: String,
  pub proxy_url: String,
  pub secret: String,
}

/// One installation token from `/github/token`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoToken {
  pub repositories: Vec<String>,
  pub token: String,
  pub expires_at: String,
}

/// Tokens by lowercase `owner/name`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCache {
  pub tokens: HashMap<String, CachedToken>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedToken {
  pub token: String,
  /// Unix seconds.
  pub expires_at: i64,
}

pub fn read_config(path: &Path) -> Result<IntegrationConfig, String> {
  let text = std::fs::read_to_string(path).map_err(|e| {
    format!(
      "{} is unreadable ({e}): this is not a treq cloud sandbox, or its setup has not finished",
      path.display()
    )
  })?;
  serde_json::from_str(&text).map_err(|e| format!("{} is malformed: {e}", path.display()))
}

/// `it1.<placement_id>.<expiry>.<mac>`, `mac` lowercase hex HMAC-SHA256 over
/// `it1.<placement_id>.<expiry>` keyed with the integration secret.
pub fn request_token(secret: &str, placement_id: &str, expiry: u64) -> String {
  use hmac::{Hmac, KeyInit, Mac};
  let payload = format!("it1.{placement_id}.{expiry}");
  #[expect(clippy::expect_used, reason = "HMAC accepts keys of any length")]
  let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("hmac key");
  mac.update(payload.as_bytes());
  let digest: String = mac
    .finalize()
    .into_bytes()
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();
  format!("{payload}.{digest}")
}

impl TokenCache {
  /// A cached token for `repository` with enough time left at `now`.
  pub fn fresh(&self, repository: &str, now: i64) -> Option<&str> {
    self
      .tokens
      .get(&repository.to_ascii_lowercase())
      .filter(|cached| cached.expires_at - now > REUSE_MARGIN_SECS)
      .map(|cached| cached.token.as_str())
  }

  /// Records every repository each token covers.
  pub fn insert(&mut self, tokens: &[RepoToken]) {
    for token in tokens {
      let Ok(expires_at) = chrono::DateTime::parse_from_rfc3339(&token.expires_at) else {
        continue;
      };
      for repository in &token.repositories {
        self.tokens.insert(
          repository.to_ascii_lowercase(),
          CachedToken {
            token: token.token.clone(),
            expires_at: expires_at.timestamp(),
          },
        );
      }
    }
  }
}

/// Asks the proxy for tokens for `repositories`, signing with `config`.
pub async fn fetch_tokens(
  client: &reqwest::Client,
  config: &IntegrationConfig,
  repositories: &[String],
  now: u64,
) -> Result<Vec<RepoToken>, String> {
  #[derive(Deserialize)]
  struct Refused {
    repository: String,
    error: String,
  }
  #[derive(Deserialize)]
  struct Answer {
    #[serde(default)]
    tokens: Vec<RepoToken>,
    #[serde(default)]
    errors: Vec<Refused>,
    #[serde(default)]
    error: Option<String>,
  }
  let auth = request_token(
    &config.secret,
    &config.placement_id,
    now + REQUEST_TOKEN_TTL_SECS,
  );
  let response = client
    .post(format!(
      "{}/github/token",
      config.proxy_url.trim_end_matches('/')
    ))
    .bearer_auth(auth)
    .json(&serde_json::json!({ "repositories": repositories }))
    .send()
    .await
    .map_err(|e| format!("integration-proxy unreachable: {e}"))?;
  let status = response.status();
  let answer: Answer = response
    .json()
    .await
    .map_err(|e| format!("integration-proxy answered {status} without JSON: {e}"))?;
  if answer.tokens.is_empty() {
    let reasons: Vec<String> = answer
      .errors
      .iter()
      .map(|r| format!("{}: {}", r.repository, r.error))
      .chain(answer.error)
      .collect();
    return Err(if reasons.is_empty() {
      format!("integration-proxy answered {status}")
    } else {
      reasons.join("; ")
    });
  }
  Ok(answer.tokens)
}

/// A token for `repository`: from the cache at `cache_path` when it has
/// time left, otherwise fetched with the config at `config_path` and cached.
pub async fn token_for(
  client: &reqwest::Client,
  config_path: &Path,
  cache_path: &Path,
  repository: &str,
  now: i64,
) -> Result<String, String> {
  // A missing or unreadable cache is just empty.
  let mut cache: TokenCache = std::fs::read_to_string(cache_path)
    .ok()
    .and_then(|text| serde_json::from_str(&text).ok())
    .unwrap_or_default();
  if let Some(token) = cache.fresh(repository, now) {
    return Ok(token.to_string());
  }
  let config = read_config(config_path)?;
  let now_secs = u64::try_from(now).map_err(|e| format!("clock is before 1970: {e}"))?;
  let tokens = fetch_tokens(client, &config, &[repository.to_string()], now_secs).await?;
  cache.insert(&tokens);
  let token = cache
    .fresh(repository, now)
    .map(String::from)
    .ok_or_else(|| format!("integration-proxy returned no token for {repository}"))?;
  let text = serde_json::to_string(&cache).map_err(|e| e.to_string())?;
  write_private(cache_path, &text)?;
  Ok(token)
}

/// The cache holds live tokens: it is written only into a directory this
/// user owns and no one else can write, never through a link, and only into
/// a file this user owns, readable by them alone.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
  use std::io::Write as _;
  let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
  let dir = path.parent().ok_or_else(|| fail(&"no directory"))?;
  let mut options = std::fs::OpenOptions::new();
  options.write(true).create(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
    std::fs::DirBuilder::new()
      .recursive(true)
      .mode(0o700)
      .create(dir)
      .map_err(|e| fail(&e))?;
    let meta = std::fs::metadata(dir).map_err(|e| fail(&e))?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    if meta.uid() != me || meta.mode() & 0o022 != 0 {
      return Err(fail(&"refusing a cache directory another user can write"));
    }
    options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
  }
  #[cfg(not(unix))]
  std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
  let mut file = options.open(path).map_err(|e| fail(&e))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let meta = file.metadata().map_err(|e| fail(&e))?;
    // SAFETY: as above.
    if meta.uid() != unsafe { libc::geteuid() } {
      return Err(fail(&"refusing a cache file another user owns"));
    }
    file
      .set_permissions(std::fs::Permissions::from_mode(0o600))
      .map_err(|e| fail(&e))?;
  }
  file.set_len(0).map_err(|e| fail(&e))?;
  file.write_all(text.as_bytes()).map_err(|e| fail(&e))
}

/// The `owner/name` a git credential request (`protocol=…`, `host=…`,
/// `path=…` lines) asks about, when it is for github.com over https.
pub fn credential_repository(request: &str) -> Option<String> {
  let field = |name: &str| {
    request
      .lines()
      .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
  };
  if field("protocol")? != "https" || field("host")? != "github.com" {
    return None;
  }
  let path = field("path")?;
  let path = path.strip_suffix(".git").unwrap_or(path);
  let (owner, name) = path.split_once('/')?;
  (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then(|| path.to_string())
}

/// The git credential helper's answer for `token`.
pub fn credential_answer(token: &str) -> String {
  format!("username=x-access-token\npassword={token}\n")
}

/// The repository a `gh` invocation names with `-R`/`--repo`, if any.
pub fn gh_repo_flag(args: &[String]) -> Option<String> {
  let mut iter = args.iter();
  while let Some(arg) = iter.next() {
    if arg == "-R" || arg == "--repo" {
      return iter.next().cloned();
    }
    if let Some(value) = arg.strip_prefix("--repo=") {
      return Some(value.to_string());
    }
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;

  const SECRET: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
  const PLACEMENT: &str = "11111111-1111-1111-1111-111111111111";
  // integration-proxy's lib.test.ts checks the same vector.
  const VECTOR: &str = "it1.11111111-1111-1111-1111-111111111111.1800000300.f02f52f8f67b6774a7f2ec2bc93e2211b6f76df76e5be3af643f60b4d0380535";

  #[test]
  fn request_token_matches_the_proxy() {
    assert_eq!(request_token(SECRET, PLACEMENT, 1_800_000_300), VECTOR);
  }

  #[test]
  fn reads_the_config_machine_setup_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("integration.json");
    std::fs::write(
      &path,
      r#"{"placement_id":"pl-1","proxy_url":"https://p.supabase.co/functions/v1/integration-proxy","secret":"s"}"#,
    )
    .unwrap();
    assert_eq!(
      read_config(&path).unwrap(),
      IntegrationConfig {
        placement_id: "pl-1".into(),
        proxy_url: "https://p.supabase.co/functions/v1/integration-proxy".into(),
        secret: "s".into(),
      }
    );
    let missing = read_config(&dir.path().join("none.json")).unwrap_err();
    assert!(missing.contains("not a treq cloud sandbox"), "{missing}");
  }

  #[test]
  fn cache_reuses_a_token_until_five_minutes_before_expiry_for_every_repo_it_covers() {
    let mut cache = TokenCache::default();
    cache.insert(&[RepoToken {
      repositories: vec!["Tznc/Treq".into(), "tznc/biz-tools".into()],
      token: "ghs_1".into(),
      expires_at: "2027-01-01T01:00:00Z".into(),
    }]);
    let expiry = 1_798_765_200; // 2027-01-01T01:00:00Z
    assert_eq!(cache.fresh("tznc/treq", expiry - 600), Some("ghs_1"));
    assert_eq!(cache.fresh("TZNC/BIZ-TOOLS", expiry - 600), Some("ghs_1"));
    assert_eq!(cache.fresh("tznc/treq", expiry - 200), None);
    assert_eq!(cache.fresh("acme/app", expiry - 600), None);
  }

  #[tokio::test]
  async fn fetch_tokens_signs_the_request_and_reads_the_tokens() {
    use wiremock::{
      matchers::{body_json, header, method, path},
      Mock, MockServer, ResponseTemplate,
    };
    let server = MockServer::start().await;
    let token = request_token(SECRET, PLACEMENT, 1_000 + REQUEST_TOKEN_TTL_SECS);
    Mock::given(method("POST"))
      .and(path("/functions/v1/integration-proxy/github/token"))
      .and(header("authorization", format!("Bearer {token}").as_str()))
      .and(body_json(serde_json::json!({ "repositories": ["tznc/treq"] })))
      .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "tokens": [{ "repositories": ["tznc/treq"], "token": "ghs_1", "expires_at": "2027-01-01T00:00:00Z" }],
        "errors": [],
      })))
      .expect(1)
      .mount(&server)
      .await;
    let config = IntegrationConfig {
      placement_id: PLACEMENT.into(),
      proxy_url: format!("{}/functions/v1/integration-proxy", server.uri()),
      secret: SECRET.into(),
    };
    let tokens = fetch_tokens(
      &reqwest::Client::new(),
      &config,
      &["tznc/treq".into()],
      1_000,
    )
    .await
    .unwrap();
    assert_eq!(tokens[0].token, "ghs_1");
  }

  #[tokio::test]
  async fn fetch_tokens_reports_why_a_repository_was_refused() {
    use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
        "tokens": [],
        "errors": [{ "repository": "tznc/treq", "code": "github_permission_denied",
                     "error": "The sandbox owner cannot push to this repository" }],
      })))
      .mount(&server)
      .await;
    let config = IntegrationConfig {
      placement_id: PLACEMENT.into(),
      proxy_url: server.uri(),
      secret: SECRET.into(),
    };
    let err = fetch_tokens(
      &reqwest::Client::new(),
      &config,
      &["tznc/treq".into()],
      1_000,
    )
    .await
    .unwrap_err();
    assert!(err.contains("cannot push to this repository"), "{err}");
  }

  #[tokio::test]
  async fn token_for_fetches_once_and_then_serves_from_the_cache_file() {
    use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "tokens": [{ "repositories": ["tznc/treq"], "token": "ghs_1", "expires_at": "2027-01-01T01:00:00Z" }],
        "errors": [],
      })))
      .expect(1)
      .mount(&server)
      .await;
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("integration.json");
    std::fs::write(
      &config_path,
      serde_json::json!({ "placement_id": PLACEMENT, "proxy_url": server.uri(), "secret": SECRET })
        .to_string(),
    )
    .unwrap();
    let cache_path = dir.path().join("cache").join("github-tokens.json");
    let client = reqwest::Client::new();
    let now = 1_798_765_200 - 3_000;
    for _ in 0..2 {
      let token = token_for(&client, &config_path, &cache_path, "tznc/treq", now)
        .await
        .unwrap();
      assert_eq!(token, "ghs_1");
    }
    assert!(cache_path.exists());
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn token_cache_is_private_and_never_written_through_a_link() {
    use std::os::unix::fs::PermissionsExt as _;
    use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "tokens": [{ "repositories": ["tznc/treq"], "token": "ghs_1", "expires_at": "2027-01-01T01:00:00Z" }],
        "errors": [],
      })))
      .mount(&server)
      .await;
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("integration.json");
    std::fs::write(
      &config_path,
      serde_json::json!({ "placement_id": PLACEMENT, "proxy_url": server.uri(), "secret": SECRET })
        .to_string(),
    )
    .unwrap();
    let client = reqwest::Client::new();
    let now = 1_798_765_200 - 3_000;
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let cache_path = dir.path().join("cache").join("github-tokens.json");
    token_for(&client, &config_path, &cache_path, "tznc/treq", now)
      .await
      .unwrap();
    assert_eq!(mode(cache_path.parent().unwrap()), 0o700);
    assert_eq!(mode(&cache_path), 0o600);

    // A link planted where the cache goes is not written through.
    let victim = dir.path().join("victim");
    std::fs::write(&victim, "keep").unwrap();
    let linked = dir.path().join("linked").join("github-tokens.json");
    std::fs::create_dir(linked.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&victim, &linked).unwrap();
    let _ = token_for(&client, &config_path, &linked, "tznc/treq", now).await;
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");

    // So is a cache directory others can write to.
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    let in_shared = shared.join("github-tokens.json");
    let _ = token_for(&client, &config_path, &in_shared, "tznc/treq", now).await;
    assert!(!in_shared.exists(), "no cache in a shared directory");
  }

  #[test]
  fn credential_requests_name_the_repository() {
    let request = "protocol=https\nhost=github.com\npath=tznc/treq.git\n";
    assert_eq!(credential_repository(request).as_deref(), Some("tznc/treq"));
    assert_eq!(
      credential_repository("protocol=https\nhost=github.com\npath=tznc/treq\n").as_deref(),
      Some("tznc/treq")
    );
    // No path (useHttpPath off), another host, or plain http: not ours.
    assert_eq!(
      credential_repository("protocol=https\nhost=github.com\n"),
      None
    );
    assert_eq!(
      credential_repository("protocol=https\nhost=gitlab.com\npath=a/b\n"),
      None
    );
    assert_eq!(
      credential_repository("protocol=http\nhost=github.com\npath=a/b\n"),
      None
    );
    assert_eq!(
      credential_answer("ghs_1"),
      "username=x-access-token\npassword=ghs_1\n"
    );
  }

  #[test]
  fn gh_repo_flag_reads_both_spellings() {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
      gh_repo_flag(&args(&["pr", "list", "-R", "tznc/treq"])).as_deref(),
      Some("tznc/treq")
    );
    assert_eq!(
      gh_repo_flag(&args(&["pr", "list", "--repo", "tznc/treq"])).as_deref(),
      Some("tznc/treq")
    );
    assert_eq!(
      gh_repo_flag(&args(&["pr", "list", "--repo=tznc/treq"])).as_deref(),
      Some("tznc/treq")
    );
    assert_eq!(gh_repo_flag(&args(&["pr", "list"])), None);
  }
}
