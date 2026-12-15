#!/usr/bin/env sh
# Builds the tree-sitter Markdown grammar that test/ast-grep/prose/sgconfig.yml
# loads as a custom ast-grep language. ast-grep ships no Markdown parser, and the
# HTML parser cannot tell prose from code fences.
set -eu

VERSION=0.3.2
SHA256=f582346e65479e1d6d025e9b785421f623eb549390c550899005fd6f7f37d739
URL="https://registry.npmjs.org/@tree-sitter-grammars/tree-sitter-markdown/-/tree-sitter-markdown-$VERSION.tgz"

root=$(cd "$(dirname "$0")/.." && pwd)
lib_dir="$root/test/ast-grep/prose/lib"
lib="$lib_dir/markdown.so"
stamp="$lib_dir/version"

if [ -f "$lib" ] && [ "$(cat "$stamp" 2>/dev/null)" = "$VERSION" ]; then
  exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/grammar.tgz" "$URL"
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum "$tmp/grammar.tgz" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$tmp/grammar.tgz" | cut -d' ' -f1)
fi
if [ "$actual" != "$SHA256" ]; then
  echo "tree-sitter-markdown $VERSION: sha256 mismatch ($actual)" >&2
  exit 1
fi

tar -xzf "$tmp/grammar.tgz" -C "$tmp"
src="$tmp/package/tree-sitter-markdown/src"
mkdir -p "$lib_dir"
${CC:-cc} -shared -fPIC -O2 -I "$src" "$src/parser.c" "$src/scanner.c" -o "$lib"
echo "$VERSION" > "$stamp"
