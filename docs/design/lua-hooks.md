# Lua hooks: scripting Treq's lifecycle

Status: draft spec, no implementation. Date: 2026-12-24.

Users put Lua files in `.treq/hooks/`. Treq calls them when a workspace, commit, agent, check or pull request changes state. A hook can change or stop an operation before it runs, or start other work after it.

## What exists today

Treq already has three fixed-purpose hooks. This feature generalizes them; it does not replace them in v1.

| Today | Fires | Limit |
|---|---|---|
| `setup_script` (`core/checks.rs`) | Workspace created | One shell command, no context passed in |
| `auto_review_trigger` (`auto_review.rs`) | Commit, rebase or pull | One trigger, one action. Never fires from the CLI, so an agent's `treq commit` starts no review |
| `treq notify --agent-exited` (`notify_dispatch.rs`) | Agent exits | OS notification only |

`auto_review::notify` is called at the end of the commit, rebase and pull functions in `core/workspaces.rs`. Those calls are the pattern for the new event bus.

## Hook model

```lua
treq.on("commit.creating", function(e)
  if e.message:match("^wip") then treq.veto("no wip commits") end
end)
```

- **Before events** end in `-ing`. They run synchronously before the operation takes any lock. A handler returns a table of fields to change, calls `treq.veto(reason)`, or returns nothing.
- **After events** are past tense. They run on a background queue, one at a time per repository, once the operation has released its locks. They cannot fail the operation.
- Handlers run in file name order. Each before handler sees the changes made by the one before it.

### Events

| Event | Changeable fields | Seam |
|---|---|---|
| `workspace.creating` | `branch`, `title`, `description`, `source_branch`, `sparse`, `symlinks` | `create_new_workspace`, before branch name resolution |
| `workspace.created` | | Same function, after registration |
| `workspace.ready` | | Setup script finished, or none configured |
| `workspace.rebased`, `workspace.pulled` | | The existing `auto_review::notify` calls |
| `workspace.conflicted` | | After rebase or pull, on the change from clean to conflicted |
| `workspace.merging` | `message`, `strategy` | `merge_workspace_landing`, `merge_workspace_on_github` |
| `workspace.merged` | | `finish_merge_landing`, shared by local and GitHub merges |
| `workspace.archived`, `workspace.deleted` | | `forget_workspace_record` |
| `commit.creating` | `message` | `commit_workspace_locked`, before its lock |
| `commit.created` | | Same function, after its lock |
| `push.starting` (veto only), `push.finished` | | `push_workspace_to_remote` |
| `agent.starting` | `prompt`, `agent`, `model`, `mode` | `start_agent_task`, `launch_session` |
| `agent.idle`, `agent.asking` | | `agent_msg/idle.rs` reads the screen on demand; this needs a poll for transitions |
| `agent.exited` | | `NotifyEvent::AgentExited` |
| `check.finished` | | The three `finish_workflow_run` calls in `core/checks.rs` |
| `pr.opened`, `pr.ci_changed`, `pr.review_changed` | | `PrStatusManager::set_on_update`, comparing old and new cache entries |

`agent.idle` and `agent.asking` cover Claude, Codex, Cursor and Copilot. The screen reader does not know Devin or Gemini. The `pr.*` events need the app open, because only the app polls GitHub. Autosave commits made by checks fire no commit events.

### API

| Function | Before handlers | After handlers |
|---|---|---|
| `treq.workspace.get`, `.list`, `.children`; `treq.store.get`; `treq.log` | yes | yes |
| `treq.veto(reason)` | yes | no |
| `treq.workspace.create`, `.set`, `.archive`; `treq.commit`; `treq.push` | no | yes |
| `treq.agent.start`, `.send`; `treq.checks.run`; `treq.pr.open` | no | yes |
| `treq.notify`; `treq.store.set` | no | yes |
| `treq.exec(cmd, opts)`: runs through `core/shell_step.rs` in the workspace | no | yes |

Before handlers are read-only. An action there would wait on a repository lock that its own operation is about to take. There is no HTTP function; use `treq.exec` with `curl` or `gh`. `treq.store` is a small per-repository key-value table in `.treq/local.db`.

Hooks cannot merge a workspace in v1. Merging stays a person's action.

## What this makes possible

Each recipe marked † was run in the spike against a recording host.

| Goal | Hooks |
|---|---|
| Put the Linear key in branch names and commit messages † | `workspace.creating`, `commit.creating` |
| Refuse to commit `.env` files † | `commit.creating` |
| Run checks when an agent stops, send it the failures, then open a draft PR † | `agent.idle`, `check.finished` |
| Start an agent on conflicts left by a rebase † | `workspace.conflicted` |
| Start an agent in plan mode when a reviewer requests changes † | `pr.review_changed` |
| Send flaky-test tasks to Codex and add house rules to every prompt † | `agent.starting` |
| Fix failing GitHub CI | `pr.ci_changed` |
| Stop a push whose last check failed | `push.starting` |
| Create a database per workspace and drop it afterwards | `workspace.ready`, `workspace.deleted` with `treq.exec` |
| Post to Slack when an agent needs approval | `agent.asking` with `treq.exec` |

The agent loop, complete:

```lua
local MAX = 3

treq.on("agent.idle", function(e)
  if e.workspace.has_changes then treq.checks.run(e.workspace.id) end
end)

treq.on("check.finished", function(e)
  local key = "retries:" .. e.workspace.id
  if e.status == "passed" then
    treq.store.set(key, 0)
    if not e.workspace.pr then treq.pr.open(e.workspace.id, { draft = true }) end
    return
  end
  local n = (treq.store.get(key) or 0) + 1
  treq.store.set(key, n)
  if n > MAX then
    treq.notify(e.workspace.branch .. " still fails " .. e.workflow)
  else
    treq.agent.send(e.workspace.id, e.workflow .. " failed. Fix it:\n" .. e.log_tail)
  end
end)
```

**Not possible in v1:** custom UI, new commands or keybindings, timers, hooks on every file save, and hooks on remote hosts that have not trusted the repository.

**Not a policy tool:** an agent can run `jj commit` or edit files directly, and no hook sees it. Enforce rules that matter in CI.

## Where hooks live

- **Repository:** `<repo>/.treq/hooks/*.lua`, committed and shared. Treq reads them from the home repository, never from a workspace, so an agent's edit has no effect until it reaches the home checkout.
- **User:** `hooks/*.lua` in the app data directory. They apply to every repository and run first.

`.treq/hooks/` needs an exception in the built-in ignore rules (`jj.rs`), beside `.treq/workflows/`. Config sync leaves hooks out in v1: synced hooks would be code arriving on a machine that has not approved it.

## Safety

**Trust.** Repository hooks run only after the user approves them. Checks trust a repository once, which suits commands a person starts. Hooks start by themselves, so approval is tied to a hash of the hook files. A pull that changes them turns repository hooks off until the user approves again.

**Sandbox.** Scripts get no `io`, `require`, `os.execute` or `os.getenv`. `treq.exec` is the only way out, so approving a repository's hooks means approving its shell commands. The approval prompt lists the files and says so.

**Limits.** 250 ms of Lua time and 16 MiB per handler. Time inside `treq.*` calls does not count; `treq.exec` has its own 60 s limit.

**Runaway loops.** Two guards, because agents cost money:
- An event caused by a hook carries a depth. Treq drops events deeper than 3 and logs it.
- Depth is lost once work passes through an agent (`send`, then `agent.idle`). So hooks may start or message agents at most 10 times per workspace per hour. Past that, Treq notifies the user.

**Errors.** A before handler that crashes or times out does not block the operation: Treq shows a warning and continues. `treq.on(name, { on_error = "block" }, fn)` blocks instead. A veto is recorded by the host, so a script's own `pcall` cannot swallow it.

**Visibility.** Each run is recorded with its event, duration, result and actions, and shown in the Logs tab. `treq hooks list` shows what is loaded and approved. `treq hooks test <event>` runs handlers with sample data and prints actions without doing them.

## Which process runs a hook

The process that did the operation runs its hooks. The app, the CLI and a remote host all go through `core/`, so one implementation covers them.

- A CLI command waits for its after hooks before it exits, as `treq add` waits for the setup script today.
- `treq.agent.*` and `treq.notify` from the CLI use the existing dispatch to the running app.
- After hooks run at most once. A crash loses queued ones; there is no durable queue in v1.

## Runtime

Luau through `mlua` 0.12. It is Lua 5.1 syntax plus extras, not Lua 5.4. Measured in a spike on x86-64 Linux:

| | Luau | Lua 5.4 |
|---|---|---|
| Stops `while true do end` | 250 ms | 250 ms |
| Stops a loop that catches the timeout with `pcall` | 250 ms | **Never stopped** (killed after 45 s) |
| Stops a slow string pattern | 250 ms | Not reached |
| Memory limit | Works | Not reached |
| Read-only globals | Built in | Must be built |
| Builds in today's musl CLI job | **No**, needs a C++ compiler | Yes |

Luau also took about 0.2 ms to create a VM, 2 µs per call and 0.5 MiB per VM. The stripped spike binary was 2.2 MB larger than an empty one, including `serde_json`.

**Build cost:** `cargo zigbuild` produced a working static musl binary, so `cli-binary.yml` and the release CLI job would move to it. The aarch64 musl, macOS and Windows builds are untested. Mobile builds leave the runtime out.

## Decisions to confirm

1. **Runtime.** **A (recommended): Luau.** B: Lua 5.4 in a child process that Treq can kill; standard Lua, but every `treq.*` call crosses a process boundary. C: shell commands in `config.yaml` that receive JSON; no new dependency, but slow to start and awkward for changing fields.
2. **Broken before handler.** **A (recommended): warn and continue**, with opt-in blocking. B: always block.
3. **Trust.** **A (recommended): approve again when hook files change.** B: reuse the one-time repository trust.

## Delivery

Each PR is under 500 lines, test-first, and can merge alone in this order.

1. `core/events.rs`: typed events and an `emit` call at the commit, rebase and pull seams; auto-review becomes its first subscriber. No behavior change.
2. Luau runtime: sandbox, limits, `treq.on`, `treq.veto`. Switch the musl jobs to zigbuild.
3. Loading and hash-based approval, `treq hooks list`, ignore-rule exception.
4. `commit.*` and `workspace.creating` / `created`: the first usable release, behind a feature preview.
5. After-event queue, depth guard, `treq.store`, `treq.notify`, `treq.exec`, run log.
6. The remaining workspace, push and check events.
7. `agent.*` events and actions, with the hourly limit.
8. `pr.*` events and `treq.pr.open`.
9. Approval prompt and hook runs in the Logs tab.
10. `treq hooks test`, editor type definitions, docs and recipes.
