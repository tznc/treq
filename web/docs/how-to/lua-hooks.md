---
sidebar_position: 7
description: Write Lua hooks that change what Treq does when it creates, commits, pushes, rebases or merges a workspace, or starts an agent.
---

# Lua Hooks

_Change what Treq does at each step of a workspace's life with small scripts._

:::note[Work in progress]

Lua hooks are a Feature Preview. Turn **Lua hooks** on in Settings → Feature Preview. Dev builds start with the preview on.

:::

A hook is a Luau function that Treq calls when something happens to a workspace, commit, agent, check or pull request. A before hook can change or stop the operation. An after hook reacts to it, for example by starting an agent or opening a pull request.

## Write a hook

1. Create `.treq/hooks/naming.lua` in the repository's home checkout. Treq does not read hooks from a workspace, so an agent's branch cannot change the hooks that run.
2. Register a function for an event:

   ```lua
   treq.on("workspace.creating", function(e)
     if not e.branch:match("^team/") then
       return { branch = "team/" .. e.branch }
     end
   end)
   ```

3. Approve the file. Open Settings → Repository, read it under **Lua hooks**, then select **Approve hooks**. From a terminal, run `treq hooks approve`.
4. Create a workspace. Its branch now starts with `team/`. Treq still ends new branch names with a short random suffix.

Treq loads every `.lua` file in the directory in name order. Commit the directory, both to share hooks with your team and to keep them: a local merge checks out the target branch in the home checkout, which removes uncommitted files. For hooks that run in every repository, put files in the `hooks` directory of Treq's app data. `treq hooks list` prints its path. Those files are yours, so they need no approval, and they run before the repository's.

## Approval

Hooks can run commands on your machine, so a repository's hooks do nothing until you approve them. Treq stores a hash of the files you approved. A changed, added or removed file stops all of the repository's hooks until you approve again. Operations carry on without them, and Treq shows a warning.

Agents cannot run `treq hooks approve` from a Treq terminal. The approval lives in `.treq/local.db`, so an agent with full disk access can still forge it. Treat approval as protection against pulled changes, not as a sandbox for agents.

## Before events

Treq waits for these hooks. Return a table to change the listed fields, or call `treq.veto("reason")` to stop the operation.

| Event | Fields you can change | Also in the event |
| --- | --- | --- |
| `workspace.creating` | `branch`, `title`, `description`, `source_branch`, `sparse`, `symlinks` | `issue` |
| `workspace.merging` | `message`, `strategy` | `workspace`, `target`, `github` |
| `commit.creating` | `message` | `workspace`, `files` |
| `push.starting` | none | `workspace`, `branch` |
| `agent.starting` | `prompt`, `agent`, `mode` | `workspace` |

When a before hook fails, Treq warns and carries on. To stop the operation instead, pass `on_error`:

```lua
treq.on("push.starting", { on_error = "block" }, function(e)
  if e.workspace and treq.workspace.has_changes(e.workspace) then
    treq.veto("commit your changes first")
  end
end)
```

## After events

Treq runs these in order on a background queue, after the operation finishes.

| Event | Fields |
| --- | --- |
| `workspace.created`, `workspace.archived`, `workspace.deleted` | `workspace` |
| `workspace.ready` | `workspace`, `setup` (`passed`, `failed` or `none`) |
| `workspace.rebased`, `workspace.pulled` | `workspace`, `conflicts` |
| `workspace.conflicted` | `workspace`, `files` |
| `workspace.merged` | `workspace`, `target`, `github`, `children` |
| `commit.created` | `workspace`, `message` |
| `push.finished` | `workspace`, `branch` |
| `agent.idle`, `agent.asking` | `workspace`, `agent` |
| `agent.exited` | `workspace` |
| `check.finished` | `workspace`, `workflow`, `status`, `log_tail` |
| `pr.opened` | `workspace`, `pr` |
| `pr.ci_changed` | `workspace`, `pr`, `ci`, `previous`, `failed` |
| `pr.review_changed` | `workspace`, `pr`, `review`, `previous` |

Every event also has `event`, `repo` and `origin`. The origin is `"hook"` when another hook caused the event. `workspace` is `nil` for the home checkout. Pull request events come from the open app, which polls GitHub.

## The treq API

Every hook can read:

| Call | Result |
| --- | --- |
| `treq.workspace.get(id)`, `treq.workspace.list()` | One workspace, or all of them |
| `treq.workspace.children(ws)` | The workspaces stacked on it |
| `treq.workspace.has_changes(ws)` | Whether it has uncommitted changes |
| `treq.checks.last(ws, workflow?)` | The last check run's `workflow` and `status` |
| `treq.store.get(key)` | A value saved for this repository |
| `treq.json.encode(value)`, `treq.json.decode(text)` | JSON conversion |
| `treq.log(...)` | Writes a line to the Hooks logs |

Only after hooks can act:

| Call | Effect |
| --- | --- |
| `treq.workspace.create{ branch, title?, description?, source_branch? }` | Creates a workspace and returns it |
| `treq.workspace.set(ws, { title?, description?, target? })` | Changes a workspace |
| `treq.workspace.archive(ws)` | Archives a workspace |
| `treq.commit(ws, message)`, `treq.push(ws)` | Commits or pushes |
| `treq.agent.start(ws, { prompt, agent?, mode? })` | Starts an agent |
| `treq.agent.send(ws, message)` | Types into an idle agent |
| `treq.checks.run(ws, workflow?)` | Runs checks and returns their status |
| `treq.pr.get(ws)`, `treq.pr.open(ws, { title?, body?, draft? }?)` | Reads or opens a pull request, a draft by default |
| `treq.exec(command, { workspace?, env?, timeout? }?)` | Runs a shell command and returns `ok`, `code`, `stdout` and `stderr` |
| `treq.notify(message)` | Shows a notification |
| `treq.store.set(key, value)`, `treq.store.delete(key)` | Saves or removes a value |

A hook cannot merge, draw UI, set timers or make HTTP requests. Use `treq.exec` with `curl` for a request. Pass event text through `env`, never inside the command string, because a branch name or title can contain shell syntax.

## Example: send failed checks to the agent

```lua
treq.on("check.finished", function(e)
  if not e.workspace or e.status ~= "failed" then return end
  local key = "retries:" .. e.workspace.id
  local tries = (treq.store.get(key) or 0) + 1
  if tries > 3 then return end
  treq.store.set(key, tries)
  treq.agent.send(e.workspace, e.workflow .. " failed. Fix it:\n" .. e.log_tail)
end)
```

## Example: resolve rebase conflicts

```lua
treq.on("workspace.conflicted", function(e)
  treq.agent.start(e.workspace, {
    prompt = "Resolve the conflicts in " .. table.concat(e.files, ", "),
  })
end)
```

## Test and debug

`treq hooks test commit.creating --data '{"message":"x"}'` runs your hooks against a sample event. Actions are printed, not performed. `treq hooks types` prints type definitions for `luau-lsp`, so your editor can complete and check hooks. Errors and `treq.log` lines are in the **Logs** tab under **Hooks**.

## Limits

- Each call gets 250 ms of Lua time and 16 MiB of memory. Time inside `treq` calls does not count.
- `treq.exec` stops a command after 60 seconds, or sooner if you set `timeout`. It runs in the event's workspace, or in the home checkout for an event without one or whose workspace was archived, deleted or merged. A workspace that is gone for another reason is an error.
- Hooks started by other hooks stop after three levels.
- Hooks can start or message agents ten times an hour in each workspace.
- Settings and the Logs tab do not show the hooks of a Remote SSH repository.

## Next Steps

- [CLI reference](/docs/reference/cli): the `treq hooks` commands
- [Logs](/docs/concepts/logs): where hook output goes
- [Customizing Settings](/docs/how-to/customizing-settings): turn the preview on
