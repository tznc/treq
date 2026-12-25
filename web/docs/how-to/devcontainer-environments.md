---
sidebar_position: 6
description: Run Treq agent sessions and terminals inside a devcontainer, from the repository or shared across a project. Needs Docker and the Dev Containers CLI. Feature Preview.
---

# Devcontainer Environments

:::note[Work in progress]

Devcontainer environments are a Feature Preview. Turn **Devcontainer environments** on in Settings → Feature Preview. Dev builds start with the flag on.

:::

A repository with a `.devcontainer/devcontainer.json` (or `.devcontainer.json`) can run its agent sessions and terminals inside that container instead of on your machine. The Treq window, repository state and workspaces stay local. Only the processes move into the container. The same `devcontainer.json` also starts the repository in [cloud development environments](/compare/cloud-development-environments) such as GitHub Codespaces.

## Prerequisites

- A running Docker engine (Docker Desktop or equivalent).
- The Dev Containers CLI on `PATH`: `npm install -g @devcontainers/cli`.
- Other agent CLIs you want to run (Codex, Cursor (now Grok Build) and so on) installed inside the container, for example with a Dev Container Feature in your `devcontainer.json`.

## Share a devcontainer across repositories

A repository without its own config can use one you keep elsewhere, so nothing is checked in to it. Treq stores the path to that file, not a copy. It uses the first of these that is set:

1. The repository's `.devcontainer/devcontainer.json` or `.devcontainer.json`.
2. The project's path. Open **Project Instructions…** from the project menu of a saved project and set **Devcontainer (this computer only)**.
3. The application's path. Open **Settings → Application** and set **Devcontainer (this computer only)**.

Setting a path makes that devcontainer the default: a repository that uses it runs new terminals and agents there until you pick **Local**. A repository's own config is only used once you pick **Devcontainer**, since it can run commands on your computer.

Type the path or pick the file with **Choose file…**. The file must be named `devcontainer.json` or `.devcontainer.json`, and the path must be a full one or start with `~/`. If the file is later moved, Treq reports the missing path instead of using the next config.

To keep every config in one place, put them in a private repository, such as `~/configs/node/devcontainer.json`, and add that repository to the project. A `Dockerfile` next to the file can be referenced by relative path. The paths stay on this computer, including for team projects, so each person sets their own.

If a repository is in several projects, Treq uses the most recently opened one that has a path. Each repository still gets its own container. A container that already exists keeps the config it was created with, so remove it with `docker rm -f` to apply a change.

## Claude Code in the container

When Treq starts the container it adds the [Claude Code feature](https://github.com/anthropics/devcontainer-features) (and the Node feature it needs, unless your config already has one). Claude Code keeps its sign-in and settings in a Docker volume named `treq-claude-config`, mounted at `/treq/claude-config` and set as `CLAUDE_CONFIG_DIR` in every Treq terminal. Sign in once from a container terminal (run `claude`). Every repository's container and every rebuild reuses that sign-in.

To manage Claude Code yourself, list `ghcr.io/anthropics/devcontainer-features/claude-code` in your `devcontainer.json`. Treq then leaves the feature to your config but still mounts the config volume.

## The treq CLI in the container

Treq also copies the `treq` CLI matching the app's version into `/usr/local/bin/treq`, so agents can run `treq` commands in the container as they do on the host. It downloads the static Linux build (x86_64 or arm64) from the app's GitHub release once, then reuses it. If the download fails, the container still starts without the CLI and Treq logs a warning.

To use a local build instead, for example a development version with no release yet, set `TREQ_DEVCONTAINER_CLI` to the path of a Linux `treq` binary before starting Treq. Build one with `cargo build --release --no-default-features --bin treq --target x86_64-unknown-linux-musl`.

## Switch environment

1. Open the repository and find the environment button in the task composer, next to the agent picker. It reads **Local** unless a project or application config applies.
2. Choose **Devcontainer**. Treq runs `devcontainer up` for the repository and shows a spinner until the container is running. The first start builds the image and can take several minutes.
3. Start an agent or open a terminal. New sessions in every workspace of the repository now start inside the container.

The same picker sits in the terminal pane controls. Switching back to **Local** affects only new sessions. Sessions already running stay where they started. The choice is saved per repository.

## How it works

Treq starts its own container for the repository, labelled `treq.repo=<repository path>`, separate from any container your editor opened for the same folder. It bind-mounts two host directories at the same paths inside the container:

- the repository, which contains every Treq workspace under `.treq/workspaces/`
- the system temp directory, where Treq writes agent prompt and settings files

Because the paths match, Treq passes host paths to the container unchanged. Each terminal runs `devcontainer exec` with a login shell in the session's working directory.

## Limitations

- Remote SSH repositories ignore this setting.
- Treq does not stop the container. Stop it with `docker stop` when you are done. The next terminal or agent starts it again.
