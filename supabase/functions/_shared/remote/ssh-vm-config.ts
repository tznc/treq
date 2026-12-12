// Shell command generators for configuring SSH trust on an already-booted
// managed VM. These are run
// through `ManagedComputeProvider.execOnMachine`, not interpolated from
// frontend text (PRD "Do not interpolate frontend text into remote shell
// scripts") - every value here is server-generated: a CA public key line or
// an already-validated OpenSSH public key line.

import type { ParsedPublicKey } from "./ssh-keys.ts";
import { base64Encode } from "./ssh-wire.ts";

const MANAGED_SSH_USER_HOME = "/home/treq";
const TRUSTED_CA_MARKER_FILE = "/etc/ssh/treq_ca.pub";
const SSHD_CONFIG_DROPIN = "/etc/ssh/sshd_config.d/60-treq-ca.conf";

// Idempotent: writes the CA public key line to a fixed path and points
// `TrustedUserCAKeys` at it via an sshd config drop-in, then reloads sshd.
// Safe to re-run (e.g. on every reprovision) since it only overwrites its own
// two files. Provider exec may run as a non-root user with passwordless sudo,
// so writes under /etc go through `$SUDO`.
export function installCaTrustCommand(caPublicKeyLine: string): string[] {
  const script = `#!/bin/sh
set -eu
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
$SUDO mkdir -p /etc/ssh/sshd_config.d
$SUDO tee "${TRUSTED_CA_MARKER_FILE}" >/dev/null <<'TREQ_CA_EOF'
${caPublicKeyLine}
TREQ_CA_EOF
$SUDO tee "${SSHD_CONFIG_DROPIN}" >/dev/null <<'TREQ_SSHD_EOF'
TrustedUserCAKeys ${TRUSTED_CA_MARKER_FILE}
TREQ_SSHD_EOF
if command -v systemctl >/dev/null 2>&1 && systemctl is-active sshd >/dev/null 2>&1; then
  $SUDO systemctl reload sshd
elif command -v systemctl >/dev/null 2>&1 && systemctl is-active ssh >/dev/null 2>&1; then
  $SUDO systemctl reload ssh
elif [ -f /var/run/sshd.pid ]; then
  $SUDO kill -HUP "$(cat /var/run/sshd.pid)"
fi
echo "treq: CA trust installed"
`;
  return ["/bin/sh", "-c", script];
}

// sshd on a managed machine. Machines have no raw TCP ingress, so sshd
// listens on loopback only and is reached through treq-gateway by the
// `remote-ssh-relay` Edge Function. Port 2222
// avoids clashing with any sshd the base image might already run.
export const MANAGED_SSHD_HOST = "localhost";
export const MANAGED_SSHD_PORT = 2222;
export const MANAGED_SSHD_SERVICE_NAME = "treq-sshd";
export const MANAGED_SSHD_LAUNCHER = "/usr/local/bin/treq-sshd";
const MANAGED_SSH_USER = "treq";

// The certificate principals sshd accepts for `treq`: the instance id, so a
// certificate issued for one instance opens no other. Written at provision
// (installPrincipalsCommand); a machine without it accepts any certificate
// naming `treq`, as machines set up before this did.
export const SSH_PRINCIPALS_FILE = "/etc/treq/ssh_principals";
// Keys revoked while the machine ran (revokeKeyCommand): sshd refuses them,
// on their own or in a certificate. Created empty at provision, because
// sshd only reads it when it existed at start.
export const SSH_REVOKED_KEYS_FILE = "/etc/treq/ssh_revoked_keys";

// Idempotent sshd install for a managed machine: installs openssh-server
// when absent, creates the login user, generates any missing host keys, and
// writes the launcher script the provider's service runs. The launcher passes every
// security-relevant option on the command line so a base-image
// sshd_config cannot widen access: loopback only, no passwords, and user
// certificates signed by the Treq CA (written by `installCaTrustCommand`).
export function installSshdCommand(): [string, string, string] {
  const script = `#!/bin/sh
set -eu
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
# Persistent terminals need nothing here: the treq CLI's own daemon holds
# them (pty_daemon.rs), so a terminal survives a relay drop and reattaches.
missing=""
[ -x /usr/sbin/sshd ] || missing="$missing openssh-server"
if [ -n "$missing" ]; then
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get update -q
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y -q $missing
fi
if ! id -u ${MANAGED_SSH_USER} >/dev/null 2>&1; then
  $SUDO useradd --create-home --shell /bin/bash ${MANAGED_SSH_USER}
fi
# useradd leaves the account locked ("!"), which sshd refuses even for
# certificate logins. "*" means no password without locking the account.
$SUDO usermod -p '*' ${MANAGED_SSH_USER}
$SUDO mkdir -p /run/sshd
$SUDO ssh-keygen -A
$SUDO tee "${MANAGED_SSHD_LAUNCHER}" >/dev/null <<'TREQ_SSHD_LAUNCHER_EOF'
#!/bin/sh
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
$SUDO mkdir -p /run/sshd
PRINCIPALS=""
if [ -s ${SSH_PRINCIPALS_FILE} ]; then PRINCIPALS="-o AuthorizedPrincipalsFile=${SSH_PRINCIPALS_FILE}"; fi
REVOKED=""
if [ -f ${SSH_REVOKED_KEYS_FILE} ]; then REVOKED="-o RevokedKeys=${SSH_REVOKED_KEYS_FILE}"; fi
exec $SUDO /usr/sbin/sshd -D -e $PRINCIPALS $REVOKED \
  -o ListenAddress=127.0.0.1 \
  -o Port=${MANAGED_SSHD_PORT} \
  -o PasswordAuthentication=no \
  -o KbdInteractiveAuthentication=no \
  -o PermitRootLogin=no \
  -o TrustedUserCAKeys=${TRUSTED_CA_MARKER_FILE} \
  -o PidFile=/run/treq-sshd.pid
TREQ_SSHD_LAUNCHER_EOF
$SUDO chmod 755 "${MANAGED_SSHD_LAUNCHER}"
echo "treq: sshd installed"
`;
  return ["/bin/sh", "-c", script];
}

// Writes the one principal sshd accepts (SSH_PRINCIPALS_FILE), root-owned,
// passed as an argument rather than in the script.
export function installPrincipalsCommand(principal: string): string[] {
  if (!/^[A-Za-z0-9._-]+$/.test(principal)) throw new Error("invalid SSH principal");
  const script = `#!/bin/sh
set -eu
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
$SUDO mkdir -p /etc/treq
printf '%s\\n' "$1" | $SUDO tee ${SSH_PRINCIPALS_FILE} >/dev/null
$SUDO chmod 644 ${SSH_PRINCIPALS_FILE}
[ -f ${SSH_REVOKED_KEYS_FILE} ] || $SUDO install -m 644 /dev/null ${SSH_REVOKED_KEYS_FILE}
echo "treq: SSH principals installed"
`;
  return ["/bin/sh", "-c", script, "treq-ssh-principals", principal];
}

// A revoked client key on a running machine: its authorized_keys entry goes
// (as removeAuthorizedKeyCommand) and the key joins SSH_REVOKED_KEYS_FILE
// when the machine has one. The key line is rebuilt from the parsed key and
// passed as an argument.
export function revokeKeyCommand(key: ParsedPublicKey): string[] {
  const script = `#!/bin/sh
set -eu
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
FILE="${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys"
if [ -f "$FILE" ]; then
  awk -v marker="$2" -v key="$1" '
    $0 == marker { skip = 1; next }
    skip > 0 { skip--; next }
    $1 " " $2 == key { next }
    { print }
  ' "$FILE" > "$FILE.treq_tmp"
  mv "$FILE.treq_tmp" "$FILE"
fi
if [ -f ${SSH_REVOKED_KEYS_FILE} ] && ! grep -qxF "$1" ${SSH_REVOKED_KEYS_FILE}; then
  printf '%s\\n' "$1" | $SUDO tee -a ${SSH_REVOKED_KEYS_FILE} >/dev/null
fi
echo "treq: key revoked"
`;
  const line = `${key.algorithm} ${base64Encode(key.blob)}`;
  return ["/bin/sh", "-c", script, "treq-revoke-key", line, `# treq-client-key:${key.fingerprintSha256}`];
}

// The gateway (`treq gateway`, from crates/treq-gateway): the relay reaches
// sshd through this WebSocket gateway, which the provider's ingress exposes
// privately (docs/design/sandbox-provider-adapter.md, D4). It runs from the
// `treq` binary the boot manifest installs, so nothing else is downloaded.
export const GATEWAY_SERVICE_NAME = "treq-gateway";
export const TREQ_BINARY = "/usr/local/bin/treq";
export const GATEWAY_SECRET_FILE = "/etc/treq/gateway.secret";
export const GATEWAY_LISTEN = "127.0.0.1:8022";

export const GATEWAY_SECRET_ENV = "TREQ_GATEWAY_SECRET";

// Writes the placement's secret, readable only by the user that runs the
// gateway. The secret arrives in the exec environment as
// $TREQ_GATEWAY_SECRET and is written by the shell's builtin printf through
// a pipe, so it is never in this script or any argv on the machine. Residual:
// Fly and Boat pass exec env as a leading `env NAME=value`, so the secret is
// in that short-lived `env` process's argv until it execs the shell.
export function installGatewaySecretCommand(): string[] {
  const script = `#!/bin/sh
set -eu
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo -n"; fi
$SUDO mkdir -p /etc/treq
$SUDO install -m 600 -o "$(id -u)" -g "$(id -g)" /dev/null ${GATEWAY_SECRET_FILE}
printf "%s\\n" "$${GATEWAY_SECRET_ENV}" | $SUDO tee ${GATEWAY_SECRET_FILE} >/dev/null
$SUDO chmod 600 ${GATEWAY_SECRET_FILE}
echo "treq: gateway secret installed"
`;
  return ["/bin/sh", "-c", script];
}

// `listen` is set per provider: loopback when the provider's ingress reaches
// the machine's loopback, 0.0.0.0:8022 when it connects to a private address.
export function gatewayServiceSpec(placementId: string, listen = GATEWAY_LISTEN): { cmd: string; args: string[] } {
  return {
    cmd: TREQ_BINARY,
    args: ["gateway", "--placement-id", placementId, "--secret-file", GATEWAY_SECRET_FILE, "--listen", listen],
  };
}

// Prints the sshd host public keys. Read over the provider's authenticated
// exec API rather than scanned over the network, so the recorded
// fingerprint comes from the machine itself instead of trust on first use.
export function readHostKeysCommand(): string[] {
  return ["/bin/sh", "-c", "cat /etc/ssh/ssh_host_ed25519_key.pub"];
}

// Idempotent authorized_keys install: appends the key only if a line with
// the same fingerprint marker comment is not already present, so repeated
// installs (retry, re-registration) never duplicate an entry.
export function installAuthorizedKeyCommand(publicKeyLine: string, fingerprintSha256: string): string[] {
  const marker = `# treq-client-key:${fingerprintSha256}`;
  const script = `#!/bin/sh
set -eu
mkdir -p "${MANAGED_SSH_USER_HOME}/.ssh"
chmod 700 "${MANAGED_SSH_USER_HOME}/.ssh"
touch "${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys"
if ! grep -qF "${marker}" "${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys" 2>/dev/null; then
  printf '%s\\n%s\\n' "${marker}" "${publicKeyLine}" >> "${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys"
fi
chmod 600 "${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys"
echo "treq: authorized key installed"
`;
  return ["/bin/sh", "-c", script];
}

// Removes exactly the two lines (marker + key) this module's install added
// for a given fingerprint, leaving every other entry untouched.
export function removeAuthorizedKeyCommand(fingerprintSha256: string): string[] {
  const marker = `# treq-client-key:${fingerprintSha256}`;
  const script = `#!/bin/sh
set -eu
FILE="${MANAGED_SSH_USER_HOME}/.ssh/authorized_keys"
if [ -f "$FILE" ]; then
  MARKER="${marker}"
  awk -v marker="$MARKER" '
    $0 == marker { skip = 1; next }
    skip > 0 { skip--; next }
    { print }
  ' "$FILE" > "$FILE.treq_tmp"
  mv "$FILE.treq_tmp" "$FILE"
fi
echo "treq: authorized key removed"
`;
  return ["/bin/sh", "-c", script];
}
