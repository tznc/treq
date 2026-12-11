//! Test helpers for the in-process SSH servers that the remote transport,
//! PTY and host-key probe tests run against.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use russh::keys::PrivateKey;
use russh::server::{self, Server};

use crate::core::remote_control_plane::{
  SshAuthentication, SshEndpoint, SshEndpointSource, TrustedHostKey,
};

pub(crate) fn test_host_key() -> PrivateKey {
  use getrandom::SysRng;
  use rand_core::UnwrapErr;
  PrivateKey::random(&mut UnwrapErr(SysRng), russh::keys::Algorithm::Ed25519).unwrap()
}

pub(crate) fn trusted_host_key(key: &PrivateKey) -> TrustedHostKey {
  TrustedHostKey {
    algorithm: "ssh-ed25519".to_string(),
    fingerprint_sha256: key
      .public_key()
      .fingerprint(russh::keys::HashAlg::Sha256)
      .to_string(),
    comment: None,
  }
}

/// Writes `key` as an OpenSSH private key file the client can load.
pub(crate) fn write_client_key(dir: &std::path::Path, key: &PrivateKey) -> String {
  let path = dir.join("id_test");
  let pem = key
    .to_openssh(russh::keys::ssh_key::LineEnding::LF)
    .unwrap();
  std::fs::write(&path, pem.as_bytes()).unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
  }
  path.to_string_lossy().into_owned()
}

/// An endpoint for a test server at `addr` that trusts `host_key`.
pub(crate) fn test_endpoint(
  id: &str,
  addr: SocketAddr,
  host_key: &PrivateKey,
  key_reference: String,
) -> SshEndpoint {
  SshEndpoint {
    id: id.to_string(),
    instance_id: None,
    source: SshEndpointSource::UserManaged,
    hostname: addr.ip().to_string(),
    port: addr.port(),
    // The test servers accept any user.
    username: "user".to_string(),
    host_keys: vec![trusted_host_key(host_key)],
    authentication: SshAuthentication::PublicKey { key_reference },
    transport: Default::default(),
    terminal_backend: Default::default(),
  }
}

/// Serves `server` on a free local port with a fresh host key.
pub(crate) async fn serve<S>(mut server: S) -> (SocketAddr, PrivateKey)
where
  S: Server + Send + 'static,
  S::Handler: Send + 'static,
{
  let host_key = test_host_key();
  let mut config = server::Config::default();
  config.keys.push(host_key.clone());
  config.auth_rejection_time = Duration::from_millis(10);
  let config = Arc::new(config);
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr = listener.local_addr().unwrap();
  tokio::spawn(async move {
    while let Ok((socket, peer)) = listener.accept().await {
      let handler = server.new_client(Some(peer));
      let config = config.clone();
      tokio::spawn(async move {
        let _ = server::run_stream(config, socket, handler).await;
      });
    }
  });
  (addr, host_key)
}
