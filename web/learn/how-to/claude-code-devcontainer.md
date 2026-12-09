---
sidebar_position: 22
description: Run Claude Code in a devcontainer. Add the Dev Container Feature, keep sign-in across rebuilds, restrict network egress and skip permission prompts safely.
---

# How to Run Claude Code in a Devcontainer

_Add Anthropic's Claude Code Dev Container Feature to `devcontainer.json`, rebuild, and run `claude` inside the container. Mount a volume for `~/.claude` so the sign-in survives rebuilds._

## Goal

Run Claude Code inside a dev container, so every command it runs executes in the container instead of on your machine, while its edits still land in your local repository. Then keep the sign-in across rebuilds and limit what the container can reach.

As of December 9, 2026, every setting below comes from Anthropic's [development containers guide](https://code.claude.com/docs/en/devcontainer). Check that page for changes before you roll this out to a team.

## Prerequisites

- Docker, running on your machine or a cloud host such as GitHub Codespaces
- An editor that supports the Dev Containers spec, such as VS Code with the Dev Containers extension, Codespaces or a JetBrains IDE. The [Dev Containers CLI](https://github.com/devcontainers/cli) works without an editor
- A Claude plan or Console account, or credentials for Amazon Bedrock, Google Cloud or Microsoft Foundry

## How do you add Claude Code to a devcontainer?

Add the Claude Code Dev Container Feature to the `features` block of `.devcontainer/devcontainer.json`, then rebuild the container. The feature installs the latest Claude Code, plus Node.js if the base image lacks it. In VS Code and Codespaces it also adds the Claude Code extension. Sign in by running `claude` in a container terminal.

```json
{
  "image": "mcr.microsoft.com/devcontainers/base:ubuntu",
  "features": {
    "ghcr.io/anthropics/devcontainer-features/claude-code:1.0": {}
  }
}
```

The `:1.0` tag pins the feature's install script, not the Claude Code version, and Claude Code auto-updates inside the container. If the build stops with `Failed to install Node.js and npm`, add `"ghcr.io/devcontainers/features/node:1": {}` above the Claude Code feature and rebuild.

In VS Code, run **Dev Containers: Rebuild Container** from the Command Palette. With the CLI, run `devcontainer up --workspace-folder .`. If no browser opens at sign-in, copy the login URL shown above the paste prompt into your browser and paste the code back.

## How do you keep the Claude Code sign-in across rebuilds?

Mount a named volume at `~/.claude` and set `CLAUDE_CONFIG_DIR` to the same path. A rebuild discards the container's home directory, which holds the sign-in token, settings and history. `CLAUDE_CONFIG_DIR` also moves `.claude.json` into the volume, so first-launch setup does not repeat after every rebuild.

```json
"mounts": [
  "source=claude-code-config-${devcontainerId},target=/home/node/.claude,type=volume"
],
"containerEnv": {
  "CLAUDE_CONFIG_DIR": "/home/node/.claude"
}
```

Replace `/home/node` with the home directory of your container's `remoteUser`. The `${devcontainerId}` suffix gives each project its own volume, as Anthropic's reference configuration does. Drop it to share one sign-in across every repository. In Codespaces, store `ANTHROPIC_API_KEY` or a token from `claude setup-token` as a Codespaces secret instead.

## How do you restrict network access?

Limit outbound traffic to the domains Claude Code needs. Anthropic's reference container in the [`anthropics/claude-code` repository](https://github.com/anthropics/claude-code/tree/main/.devcontainer) ships `init-firewall.sh`, which allows only the destinations the script lists. A firewall inside a container needs the `NET_ADMIN` and `NET_RAW` capabilities, which the reference adds through `runArgs`.

Neither the script nor the capabilities is required for Claude Code to run. Leave them out if your network already controls egress. If you add MCP servers, define them in a project-scoped `.mcp.json` and add their domains to the allowlist.

## Can you skip permission prompts in a devcontainer?

Yes, with care. The container runs Claude Code as a non-root user and keeps commands inside it, so you can pass `--dangerously-skip-permissions` for unattended runs. The CLI rejects that flag as root. Claude can still change any file in the bind-mounted repository and reach anything the network allows, so pair it with an egress firewall.

Anthropic warns that a dev container does not stop a malicious repository from reading anything inside the container, including the Claude Code credentials in `~/.claude`. Use it only with trusted repositories, and do not mount `~/.ssh` or cloud credential files from the host. Auto mode cuts prompts without turning the checks off.

## Verify

1. Run `claude --version` in a container terminal. It should print a version.
2. Rebuild the container and run `claude` again. It should not ask you to sign in.
3. Ask Claude to run `hostname`. The output should differ from your machine's hostname, because the command ran in the container.

## How does Treq run Claude Code in a devcontainer?

Treq can run its agent sessions and terminals inside a repository's devcontainer. It is a Feature Preview that you turn on in Settings, and it needs Docker and the Dev Containers CLI, `npm install -g @devcontainers/cli`. Switch the environment picker in the task composer from **Local** to **Devcontainer**, and Treq runs `devcontainer up` for the repository.

Treq adds the Claude Code feature for you unless your config already lists it, and keeps the sign-in in a Docker volume named `treq-claude-config`, set as `CLAUDE_CONFIG_DIR`. You sign in once, and every repository's container reuses it. [Devcontainer environments](/docs/how-to/devcontainer-environments) covers the setup and the limitations.

## Next Steps

- [How to run Claude Code over SSH](./claude-code-remote-ssh.md): run Claude Code on a remote machine instead of a container
- [How to add a Claude Code MCP server](./claude-code-mcp.md): share one `.mcp.json` across containers and worktrees
- [Sandbox providers for coding agents](/compare/sandbox-providers-for-coding-agents): cloud machines for unattended agents
- [Cloud development environments](/compare/cloud-development-environments): Codespaces and other hosts that start from `devcontainer.json`
- [Claude Code guide](/learn/claude-code): pricing, setup, extensions and comparisons on one page
