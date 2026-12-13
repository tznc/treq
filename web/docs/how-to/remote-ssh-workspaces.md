---
sidebar_position: 5
description: Run Treq workspaces on a machine you manage over SSH. The window stays local. Files, terminals, and agents run on the host.
---

# Remote SSH Workspaces

_Connect Treq to a machine you run yourself and work on its repositories over SSH._

:::note[Work in progress]

Remote SSH is a feature preview and is off in release builds. Turn **Remote SSH** on in Settings → Feature preview. Dev builds start with it on.

:::

Remote SSH covers machines you run yourself. For a machine that Treq creates and maintains for Pro and Team accounts, see [Cloud Workspaces](/docs/how-to/cloud-workspaces), which does not need this preview.

The Treq window stays on your computer. The host holds the repository files, `.treq` metadata, Jujutsu and Git state, workspaces, terminals, and agent processes. Treq connects with its own SSH client and runs the `treq` CLI on the host for every read and change.

## Prerequisites

Treq installs nothing on the host. Install these yourself and put them on the login shell's `PATH`:

| Tool | Status |
|---|---|
| `treq` CLI | Required. Treq runs every remote command through it. |
| Git, Jujutsu (`jj`) | Required |
| Claude Code, Codex, Cursor Agent, GitHub Copilot CLI, Devin, or Gemini CLI | At least one |
| tmux | Optional. Only for hosts set to keep terminals in tmux. |
| GitHub CLI (`gh`) | Optional. Needed for pull requests and issues. |

On your computer, you need an SSH key pair in `~/.ssh`. Treq lists the `*.pub` files there and signs in with the matching private key. It does not create or upload keys, so add the public key to the host's `~/.ssh/authorized_keys` first.

## Add an SSH host

1. Choose **File → Open via SSH...** and select **Your own VM**. On the start screen you can also select the **+** next to **SSH Hosts** (**Add SSH host**).
2. Fill in **Display name**, **Hostname or IP address**, **SSH port**, and **Username**, and pick the **SSH key**.
3. Select **Continue**. Treq asks the host for its key and shows a SHA256 fingerprint under **Confirm host trust**.
4. Compare the fingerprint with the output of `ssh-keygen -lf` on the host, then select **Trust and connect**.

Treq pins the host key. If the host later presents a different key, Treq refuses to connect.

The host appears under **SSH Hosts** on the start screen. To forget it, select **Remove host…**. Nothing on the host is deleted.

### Fill the form from an SSH alias

Select **Use an explicit SSH alias for this endpoint (optional)**, enter the **Alias**, and select **Autofill from alias**. Treq reads the hostname, port, and username for that alias from `~/.ssh/config`. The alias never grants trust. You still confirm the host key.

Treq rejects aliases that use `ProxyJump` or `ProxyCommand`, and it does not forward ports. The host must accept a direct SSH connection from your computer.

## Open a repository on the host

1. On the start screen, select the host under **SSH Hosts**.
2. Browse to the repository folder. The browser starts in your home directory. **Show hidden** reveals dot folders.
3. If the folder is a repository, select **Open**.
4. If it is not, select **Use this folder**, then do one of these:
   - Enter a **Git URL to clone** and select **Clone repository**.
   - Select **Initialize an empty repository in this folder**, then **Initialize repository**.

Treq saves the repository under its host on the start screen and reopens the last remote repository when you restart the app.

## Check the host's tools

Each host row has a tools button. It shows **Tools installed** or **Tools missing** and opens a checklist grouped as **Required**, **Agent CLI (install at least one)**, and **Optional**. Install anything missing on the host, then check again.

## Work in a remote repository

A remote repository opens in the normal workspace view. You can create, retarget, archive, and delete workspaces, read changes and diffs, commit, describe, split, undo, abandon, and revert commits, restore files, and push and pull.

A banner above the view shows the connection state, such as **Reconnecting…** or **Offline**, with **Reconnect** and **Refresh** links. If the connection drops during a change and Treq cannot confirm the result, it shows **Remote change could not be verified**. Select **Refresh** to read the current state.

:::note[Work in progress]

Some operations are not available for remote repositories yet, and Treq names them when you try. They include merging a workspace, renaming a workspace, moving changes between workspaces, stashes, conflict resolution sessions, checks and logs, review history, and repository settings. To land a remote workspace, push its branch and merge it on your hosting provider.

:::

## Terminals and agents on the host

Remote terminals and agents run on the host and start in the selected repository or workspace folder. Select **Terminal** above the workspace view to start a session or reattach to a running one.

Sessions keep running when the connection drops. When you reconnect, Treq reattaches and shows the current screen plus the last 250 lines of output.

By default the Treq daemon holds these sessions. The `treq` CLI starts it the first time a terminal opens, and it exits a minute after the last session ends. The daemon listens on a socket in `~/.treq/pty/` that only your user can open, and opens no network port. It runs on Linux and macOS hosts.

The host's tools popover shows what holds its terminals, for example **Treq daemon running (pid 4242, treq 0.5.2): 2 terminals.** To ask the host directly, run `treq pty-remote status` there:

```text
$ treq pty-remote status
Treq daemon: running (pid 4242, treq 0.5.2), 2 sessions
tmux: installed, 0 Treq sessions
```

Add `--format json` for the same report as JSON.

To keep sessions in tmux instead, select **Use tmux…** in the same popover. The host then needs tmux. Switching closes the terminals and agents running on the host. **Reset terminals…** closes every Treq terminal and agent on the host and stops the daemon.

## Troubleshooting

| Message | Fix |
|---|---|
| **Couldn't reach the host** | Check the hostname and port, and that the host accepts a direct SSH connection. Treq does not use `ProxyJump`. |
| **Authentication failed for** user@host | Check the username, and that the host's `authorized_keys` holds the public key you picked. |
| **host key mismatch** | The host presented a different key from the one you trusted. If you expected the change, remove the host and add it again. |
| **Tools missing** | Install the missing tools on the host, on the login shell's `PATH`. |
| **… is not available for remote repositories yet** | The operation runs only on local repositories for now. |

## Next Steps

- [Cloud Workspaces](/docs/how-to/cloud-workspaces)
- [Workspaces](/docs/concepts/workspaces)
- [Terminal Sessions](/docs/concepts/terminal-sessions)
- [Customizing Settings](/docs/how-to/customizing-settings)
