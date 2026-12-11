#!/usr/bin/env bash
# Checks a release has every asset the release workflow builds.
# Usage: verify-release-assets.sh VERSION < asset-names
# Prints each missing asset and exits 1 if any are missing.
set -euo pipefail

v=${1:-}
[ -n "$v" ] || { echo "usage: verify-release-assets.sh VERSION < asset-names" >&2; exit 2; }

required=(
  "treq-${v}-android-arm64.apk"
  "Treq-${v}-darwin-aarch64.app.tar.gz"
  "Treq-${v}-darwin-aarch64.dmg"
  "Treq-${v}-darwin-x64.app.tar.gz"
  "Treq-${v}-darwin-x64.dmg"
  "Treq-${v}-linux-amd64.AppImage"
  "Treq-${v}-linux-amd64.deb"
  "Treq-${v}-linux-x86_64.rpm"
  "Treq-${v}-windows-x64.exe"
  "Treq-${v}-windows-x64.msi"
  "treq-cli-${v}-linux-aarch64.tar.gz"
  "treq-cli-${v}-linux-aarch64.tar.gz.sha256"
  "treq-cli-${v}-linux-x86_64.tar.gz"
  "treq-cli-${v}-linux-x86_64.tar.gz.sha256"
)

attached=$(cat)
missing=0
for asset in "${required[@]}"; do
  if ! grep -qxF "$asset" <<<"$attached"; then
    echo "$asset"
    missing=1
  fi
done
exit "$missing"
