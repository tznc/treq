#!/usr/bin/env bash
# Writes .env for docker-compose.yml from .env.example, with a fresh
# Postgres password and JWT secret and anon / service_role keys signed with
# it. Leaves an existing file alone. Usage: generate-env.sh [path]
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
out="${1:-${here}/.env}"
if [ -e "${out}" ]; then
  echo "keeping ${out}"
  exit 0
fi

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
secret="$(openssl rand -hex 32)"
now="$(date +%s)"
jwt() {
  local header payload
  header="$(printf '{"alg":"HS256","typ":"JWT"}' | b64url)"
  payload="$(printf '{"iss":"treq-self-hosted","role":"%s","iat":%d,"exp":%d}' "$1" "${now}" "$((now + 315360000))" | b64url)"
  printf '%s.%s.%s' "${header}" "${payload}" \
    "$(printf '%s.%s' "${header}" "${payload}" | openssl dgst -sha256 -hmac "${secret}" -binary | b64url)"
}

umask 077
{
  printf 'POSTGRES_PASSWORD=%s\n' "$(openssl rand -hex 24)"
  printf 'JWT_SECRET=%s\n' "${secret}"
  printf 'ANON_KEY=%s\n' "$(jwt anon)"
  printf 'SERVICE_ROLE_KEY=%s\n' "$(jwt service_role)"
  grep -vE '^(POSTGRES_PASSWORD|JWT_SECRET|ANON_KEY|SERVICE_ROLE_KEY)=' "${here}/.env.example"
} >"${out}"
echo "wrote ${out}"
