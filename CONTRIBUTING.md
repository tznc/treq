# Contributing to treq

## Devcontainer

Open the repository in VS Code and select **Dev Containers: Reopen in Container**
for Node, Rust, and Tauri Linux build dependencies. See the
[devcontainer guide](.devcontainer/README.md) for setup, test commands, and desktop GUI limitations.

## Regenerating screenshots

The overview shot (`assets/screenshots/code.png`) is committed; to update it, capture the running app and replace the PNG. The site's landing images (listed in `web/src/data/landing-screenshots.json`) are generated, never committed: `npm run landing` in `e2e/desktop` drives the app on a demo repository and writes them into `web/static/img/landing/` (see [e2e/desktop/README.md](e2e/desktop/README.md)). The Deploy Web workflow captures them for production builds.

## Bumping the version

```bash
make bump           # prompts for the new version
make bump VERSION=0.1.3   # non-interactive
```

Updates `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `Cargo.lock` in one step.

## Profiling benchmarks

```bash
samply record cargo bench --bench sync_workspaces
```
