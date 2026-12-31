---
sidebar_position: 6
description: "Reference for the treq command-line interface: create and inspect workspaces from a terminal inside a Git or Jujutsu repository."
---

# CLI

_Reference for Treq's command-line interface._

The `treq` command lets you create and inspect [workspaces](/docs/concepts/workspaces) from a terminal. Run commands from inside a Git or Jujutsu repository, a Git worktree, or a Treq workspace, so Treq can detect the repository context.

## Exit status

- `0`: the command succeeded, or printed `--help` / `--version`.
- `1`: the command ran and failed. The error is on stderr (or in the JSON body with `--format json`).
- `2`: the invocation was malformed, for example an unknown command or a missing required argument.

The CLI does not need a display, so it works over SSH and in headless agent sandboxes.

## Supporting repositories

A window can link other local repositories to the repository it opened. Add one with **File > Add Repository…** or **Add Repository…** in the home repository row's context menu. Each linked repository gets its own home row and workspace group in the sidebar.

Workspace commands act on the repository that contains the current directory. Pass `-r <repo>` to act on a linked repository instead. `<repo>` is its path, its directory name, or a trailing path such as `org/app`. `add`, `set`, `st`, `diff`, `agent start`, `agent link`, `agent unlink`, and `commit` accept `-r`. `mv` accepts `--repo`, because `-r` is its range flag. A repository that is not linked to the current one is an error.

```bash
treq add -r api feat/new-endpoint
treq agent start -r api feat/new-endpoint "Add the endpoint"
treq st -r api feat/new-endpoint
```

## Commands

### `treq add`

Create a new workspace.

```bash
treq add <branch_name> [-d <description>] [-l <title>] [-s <source_branch> | --before <workspace>] [-p <sparse_path>]... [-k <symlink_path>]... [--exact-branch]
```

- `branch_name`: branch name for the workspace. A new branch gets a random suffix (`feat/deps-a1b2c3`) so it never collides with another branch. If a leading part of the name is already a branch (`studio` for `studio/x`), the `/` become `-` first. An existing branch keeps its name. The created name is printed.
- `-d, --description`: optional workspace description.
- `-l, --title`: optional workspace title.
- `-s, --source-branch`: branch to stack the new workspace on.
- `--before`: insert the new workspace before an existing one in its stack. It takes that workspace's target, and the workspace is rebased onto it: `main → A` becomes `main → new → A`.
- `-p, --sparse`: sparse checkout path prefix, repeatable. Only matching paths are materialized.
- `-k, --symlink`: path to symlink from the home repo into the new workspace, repeatable (e.g. `node_modules`).
- `--exact-branch`: create the new branch under exactly `branch_name`, without the suffix.

Example:

```bash
treq add feat/deps -k node_modules -k target
```

### `treq set`

Update workspace metadata. When you create a pull request for the workspace in Treq, the description is the PR body, so agents keep it current the way they would a PR description.

```bash
treq set [workspace_name] [-d <description|->] [-l <title>] [-t <target_branch>]
```

- `workspace_name`: workspace branch name. Omit it to use the current workspace.
- `-d, --description`: set the workspace description. `-` reads it from stdin. Empty input clears it.
- `-l, --title`: set the workspace title.
- `-t, --target-branch`: set the target branch and rebase the workspace's own commits onto it. Use it, not a raw `jj rebase`, to move a workspace within a stack.
- `-r, --repo`: supporting repository to act on.

`treq st` prints the description with the rest of the workspace status.

Example:

```bash
treq set -d - <<'EOF'
## Summary
- Adds rate limiting to the login endpoint
EOF
```

### `treq st`

Show workspace status.

```bash
treq st [workspace_name]
```

From a workspace directory, or with `workspace_name`, Treq prints that workspace only: its stacked parent and children, uncommitted change count, conflicted-file count, and commit count. It omits the repository default branch. If files are conflicted, it tells you to run `treq diff --conflicts`.

From the home repository with no name, it lists every workspace. GitHub pull request information is included when GitHub integration is available.

### `treq diff`

Show a workspace's changes as a unified diff.

```bash
treq diff [workspace_name] [--stat] [--conflicts]
```

Run this from a workspace directory, or pass `workspace_name`. Treq prints one diff of the workspace's commits and working copy against the point where it forked from its target branch, in the same format as `git diff`. In a workspace, use it instead of `git diff`: a workspace has no `.git` folder, so Git reads the home repository.

- `--stat`: list each changed file with its added and removed line counts, then the totals.
- `--conflicts`: print conflicted files, conflicted commits with change ids, and the conflict hunks instead of the diff. See [Commit Management](/docs/concepts/commit-management).

When the workspace has conflicts, the diff starts with a note on stderr that points to `--conflicts`.

### `treq mv`

Move selected changes from one workspace to another.

```bash
treq mv <source> <destination> -f <file> [-f <file> ...]
treq mv <source> <destination> -c <commit> [-c <commit> ...]
```

- `source`: source workspace branch name.
- `destination`: destination workspace branch name.
- `-f`: file path to move.
- `-c`: commit to move, as a change ID or commit hash (a prefix such as the 8 characters `jj log` prints works).

### `treq agent start`

Start an agent session in a workspace.

```bash
treq agent start <branch> <prompt> [-r <repo>] [-m <edit|plan>]
```

- `branch`: workspace branch name. Agents always start in a workspace, so `.` (the home repository) is rejected.
- `prompt`: prompt to send to the agent.
- `-r, --repo`: start the agent in a workspace of a [supporting repository](#supporting-repositories).
- `-m, --mode`: [permission mode](/docs/concepts/agent-sessions). Use `edit` or `plan`.
- `-a, --agent`: the agent to start: `claude`, `codex`, `cursor`, `copilot`, `devin` or `gemini`. The default is the repository's default agent.

### `treq agent link`

Link the agent session in this terminal to the other workspaces, home repositories, issues and pull requests it works on. The session's terminal header and sidebar entry list the links. Run it from a terminal Treq started for an agent.

```bash
treq agent link [<workspace>...] [-r <repo>] [--linear-issue <key>] [--github-issue <issue>] [--github-pr <pr>]
treq agent unlink [<workspace>...] [-r <repo>] [--linear-issue <key>] [--github-issue <issue>] [--github-pr <pr>]
```

- `workspace`: workspace branch name, or `.` for the home repository. With nothing to link, the command lists what the session works on.
- `-r, --repo`: the [supporting repository](#supporting-repositories) the workspaces are in.
- `--linear-issue`: a Linear issue key, such as `ENG-12`. Repeat it for more.
- `--github-issue`: a GitHub issue, as `owner/repo#12` or a number in the repository. Repeat it for more.
- `--github-pr`: a GitHub pull request, written the same way. Repeat it for more.

The workspace the session started in is always linked, and `unlink` cannot remove it.

### `treq agent msg`

Send messages between agents that Treq started, and read the messages sent to you. Run it in an agent's terminal: Treq knows the sender from that terminal. The agents can run in the same window, in another Treq window on this computer, or on a remote machine.

```bash
treq agent msg <agent> <text> [--ask] [--timeout <time>] [-r <repo>]
treq agent msg --all <text> [-r <repo>] [--everywhere]
treq agent msg --inbox [--peek] [--wait] [--types <kinds>]
treq agent msg --ack <id> [--ack <id>...]
treq agent msg --reply <id> <text>
treq agent msg --status <working|blocked|done> [--note <text>] [<agent>]
treq agent msg --list [-r <repo>] [--everywhere]
```

- `<agent>`: the agent's handle, such as `claude-2`. `--list` shows each handle with its repository and workspace. If one handle runs both in your project and outside it, the message goes to the one in your project.
- `--ask`: wait for the reply and print it. Exits with status 3 when no reply comes in time.
- `--timeout`: how long a message waits to be acknowledged or answered, such as `30s`. The default and the limit are `1m`. After that, the message leaves the inbox.
- `--all`: send to every other agent in your project, meaning the repositories of the window the agent started in. `-r` keeps only agents in that repository.
- `--everywhere`: with `--all` or `--list`, include agents outside your project. A message to a named agent reaches it whatever project it is in.
- `--inbox`: list the messages waiting for you, oldest first, and mark them read. `--peek` leaves them unread, `--wait` waits up to a minute for one, and `--types` keeps only some kinds (`message`, `ask`, `reply`, `status`).
- `--status`: report your state to the agent that last messaged you, or to the agent you name.
- `--json`: print JSON.

Treq tells an agent that a message is waiting. When the agent is idle and nobody is typing in its terminal, Treq types one line into its prompt, such as `[treq] 1 message from codex-1 (m-7f3a0c11). Read it: treq agent msg --inbox`. It never types the message text. Treq types nothing while you type in that terminal, or while the agent works or asks for approval. Instead, the terminal header shows a count, and a banner offers **Deliver**.

The Treq instance that sends a message records each step: queued, delivered, read, acknowledged, replied or timed out. The repository's `.treq/local.db` keeps the record for an hour. The system log keeps it as long as it keeps its other lines.

### `treq commit`

Create a commit from the pending changes in a workspace.

```bash
treq commit <workspace_name> -m <message> [--push]
```

- `workspace_name`: workspace branch name.
- `-m, --message`: commit message (required).
- `--push`: push the workspace to the remote after a successful commit.

This records working-copy changes in that workspace. It does not merge the workspace into its target. See [Commit Management](/docs/concepts/commit-management).

### `treq resolve`

Finish inplace conflict resolution for a conflicted commit that already has a resolve directory under `.treq/resolve/<workspace-slug>/`.

```bash
treq resolve <commit_id> [sides...]
echo '{"path/to/file": "replacement\n"}' | treq resolve <commit_id>
```

- `commit_id`: change id or commit id of the conflicted revision. Required.
- `sides`: optional conflict sides to take. Use `1`, `2`, `base`, or `both`.
- Piped stdin: JSON object of path to full file content replacements. Treq reads stdin only if it delivers data or closes within one second, so a tool that leaves stdin open does not hang the command.

When the change is clean, Treq rewrites that commit in place and deletes its resolve directory. See [Resolve commit conflicts inplace](/docs/concepts/commit-management#resolve-commit-conflicts-inplace).

### `treq send`

Send a file or stdin content to the open Treq window for preview. Images show as square thumbnails in the terminal that ran the command. Click a thumbnail to open a modal. Text opens a read-only, selectable preview.

```bash
treq send <path>
treq send -
echo "notes" | treq send
```

- `path`: existing file on disk. Omit or use `-` to read stdin.
- Image types: `png`, `jpg`, `jpeg`, `gif`, `webp`, `bmp`, `svg`.
- Everything else is treated as text.
- Piped stdin is staged under `.treq/send/` in the repo (already gitignored).
- With no path, Treq reads stdin only if it delivers data or closes within one second. Use `-` to wait for stdin however long it takes.
- When run inside a Treq terminal, previews attach to that pane via `TREQ_PTY_SESSION_ID`.

Treq must already have this repository open.

- `--browser`: open the given localhost URL or local HTML file directly in the in-app browser, instead of a preview thumbnail.

```bash
treq send --browser http://localhost:3000
treq send --browser ./dist/index.html
```

Only `http://localhost`, `http://127.0.0.1`, and `file://` URLs are allowed, matching the in-app browser's own scope. A filesystem path to an existing HTML file is resolved to a `file://` URL automatically. This switches the workspace to the Changes tab's Browser view and navigates there.

### `treq notify`

Show an OS notification for the current workspace. Agents run it when they finish a task or need input, so you can work elsewhere and come back when an agent needs you.

```bash
treq notify <message>
```

- `message`: one-line notification body. Treq joins multiple lines into one and cuts the text to 200 characters.
- `--agent-exited`: report that the agent process in this terminal exited. The body reads `Agent finished in <workspace>`. Agent sessions started by Treq run this when the agent exits on its own, so you never pass it yourself.

The notification title is the workspace branch name. In the home repository it is the repository directory name. Treq shows the notification only while no Treq window is focused. Turn notifications off with **Notify when an agent finishes** in **Settings › Application**. A skipped notification still exits with `0` and prints the reason.

The [bundled Treq skill](/docs/concepts/agent-sessions#bundled-treq-skill) tells agents to run `treq notify` with a one-line summary. Treq must already have this repository open.
