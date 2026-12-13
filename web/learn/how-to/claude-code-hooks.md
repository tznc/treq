---
sidebar_position: 17
description: Claude Code hooks explained. All 34 hook events, where hook settings live, and copy-paste examples that format edits, block files and gate stops.
---

# How to Use Claude Code Hooks

_Run your own commands at fixed points in Claude Code's loop, so the rules that cannot bend hold in every session and every worktree._

A Claude Code hook is a command that Claude Code runs when an event fires, such as before a tool call or when Claude stops. A hook can also call an HTTP endpoint, an MCP tool, a prompt or an agent. You define hooks under a `hooks` key in a settings file, usually `.claude/settings.json`. The hook reads the event as JSON on stdin, and exit code 2 blocks the action on events that support blocking.

## Goal

Turn a rule you keep writing in `CLAUDE.md`, such as "run the formatter" or "never edit `.env`", into a hook that Claude Code runs every time. Then commit it so every parallel agent on the repository follows the same rule.

As of December 2026, the event names, settings paths, and examples below come from the [Claude Code hooks guide](https://code.claude.com/docs/en/hooks-guide) and the [hooks reference](https://code.claude.com/docs/en/hooks). Check those pages for the full event list.

## Prerequisites

- Claude Code installed and available as `claude` on your `PATH`
- [`jq`](https://jqlang.org/) installed, because the examples parse hook input with it
- A repository where you can commit `.claude/settings.json`

## Hooks versus CLAUDE.md

`CLAUDE.md` is an instruction the model reads and then decides how to apply. A hook is configuration that Claude Code itself executes at the configured event, whatever the model decided. The [Claude Code best practices](https://code.claude.com/docs/en/best-practices) page draws the line this way. Guidelines go in `CLAUDE.md`. Anything that must happen every time goes in a hook, a deny rule, or a managed setting.

## Where hooks live

Hooks sit under a `hooks` key in a settings file. The file decides who the hook applies to.

| Location | Scope | Shareable |
| --- | --- | --- |
| `~/.claude/settings.json` | All your projects | No, local to your machine |
| `.claude/settings.json` | Single project | Yes, commit it to the repo |
| `.claude/settings.local.json` | Single project | No, Claude Code gitignores it when it saves a setting there |
| Managed policy settings | Organization-wide | Yes, admin-controlled |
| Plugin `hooks/hooks.json` | While the plugin is enabled | Yes, bundled with the plugin |
| Skill or subagent frontmatter | While that skill or subagent is active | Yes, defined in the file |

Hooks from every level add up. A project hook does not replace a user hook. Cloud sessions do not read your local `~/.claude/settings.json`, so put hooks a cloud session needs in the project file.

Run `/hooks` inside Claude Code to browse configured hooks grouped by event.

## Every hook event

As of December 2026, Claude Code fires 34 hook events. The last column says whether exit code 2 blocks the action. On the other events, exit 2 only shows stderr or is ignored.

| Event | When it fires | Exit 2 blocks |
| --- | --- | --- |
| `SessionStart` | A session starts, resumes, clears or compacts. Stdout is added to Claude's context | No |
| `Setup` | You start Claude Code with `--init-only`, or with `--init` or `--maintenance` in `-p` mode | No |
| `InstructionsLoaded` | A `CLAUDE.md` or `.claude/rules/*.md` file is loaded into context | No |
| `UserPromptSubmit` | You submit a prompt, before Claude reads it | Yes |
| `UserPromptExpansion` | A slash command you typed expands into a prompt | Yes |
| `PreSkillShellCommand` | A skill's injected shell command is about to run | Yes |
| `PreToolUse` | Before a tool call runs | Yes |
| `PermissionRequest` | A tool call needs a permission decision | No, deny with the JSON `decision` object |
| `PermissionDenied` | Auto mode denies a tool call | No |
| `PostToolUse` | After a tool call succeeds | No, the tool already ran |
| `PostToolUseFailure` | After a tool call fails | No |
| `PostToolBatch` | A batch of parallel tool calls resolves, before the next model call | Yes |
| `Notification` | Claude Code sends a notification, such as a permission prompt or an idle prompt | No |
| `MessageDisplay` | Claude's message text is displayed | No |
| `SubagentStart` | A subagent is spawned | No |
| `SubagentStop` | A subagent finishes | Yes, the subagent keeps working |
| `TaskCreated` | A task is created through `TaskCreate` | Yes, the task is rolled back |
| `TaskCompleted` | A task is marked complete | Yes |
| `Stop` | Claude finishes responding | Yes, Claude keeps working |
| `StopFailure` | A turn ends because of an API error | No |
| `TeammateIdle` | An agent team teammate is about to go idle | Yes |
| `ConfigChange` | A settings file changes during a session | Yes, except managed policy |
| `CwdChanged` | The working directory changes, for example after `cd` | No |
| `DirectoryAdded` | A directory is added with `/add-dir` | No |
| `FileChanged` | A file named in the matcher changes on disk | No |
| `WorktreeCreate` | Claude Code creates a worktree, for example with `--worktree`. Replaces the default git behavior | Any non-zero exit fails it |
| `WorktreeRemove` | A worktree that a `WorktreeCreate` hook made is removed | Any non-zero exit fails it |
| `PreCompact` | Before context compaction | Yes |
| `PostCompact` | After compaction completes | No |
| `PreModelSwitch` | Before a requested model switch | Yes |
| `PostModelSwitch` | After the session's model changes | No |
| `Elicitation` | An MCP server asks you for input during a tool call | Yes, the request is declined |
| `ElicitationResult` | You answer an MCP elicitation, before the answer goes back | Yes |
| `SessionEnd` | A session ends | No |

Most projects need only `PreToolUse`, `PostToolUse`, `Stop`, `Notification` and `SessionStart`. Start there and add others when a rule needs them.

For tool events, the `matcher` field filters on the tool name, such as `Bash`, `Edit|Write`, or `mcp__.*` for every [MCP tool](/learn/how-to/claude-code-mcp). Matchers are case-sensitive.

## How a hook talks to Claude Code

Claude Code passes event data to the hook as JSON on stdin. Every event includes `session_id` and `cwd`. Tool events add `tool_name` and `tool_input`.

The exit code carries the decision:

- **Exit 0** means no objection. On `PreToolUse` the call still goes through the normal permission flow, because exit 0 does not approve it.
- **Exit 2** blocks the action on events that can block. Claude Code passes stderr to Claude as feedback, so the agent can adjust.

A `PreToolUse` hook that denies a call holds in every permission mode, including `bypassPermissions`.

## Hook types

Each handler has a `type`. Most hooks are `command`, and the examples below use it.

| Type | What runs |
| --- | --- |
| `command` | A shell command that reads JSON on stdin and answers with an exit code and stdout |
| `http` | A `POST` of the same JSON to a URL, answered in the response body |
| `mcp_tool` | A tool on a configured MCP server |
| `prompt` | A single-turn prompt to a Claude model that returns a decision |
| `agent` | A subagent that can read files before it returns a decision. Experimental |

A command hook times out after 10 minutes by default. Set `timeout` in seconds on the handler to change it.

## Format every edit

This `PostToolUse` hook runs Prettier on each file Claude edits. Add it to `.claude/settings.json`:

```json
{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Edit|Write",
        "hooks": [
          {
            "type": "command",
            "command": "f=$(jq -r '.tool_input.file_path') && npx prettier --write --ignore-unknown \"$f\""
          }
        ]
      }
    ]
  }
}
```

The `Edit|Write` matcher skips files that a `Bash` command rewrites. The docs point to a `FileChanged` hook for that case.

## Block edits to protected files

Save this script as `.claude/hooks/protect-files.sh` and run `chmod +x` on it:

```bash
#!/bin/bash
INPUT=$(cat)
FILE_PATH=$(echo "$INPUT" | jq -r '.tool_input.file_path // empty')

PROTECTED_PATTERNS=(".env" "package-lock.json" ".git/")

for pattern in "${PROTECTED_PATTERNS[@]}"; do
  if [[ "$FILE_PATH" == *"$pattern"* ]]; then
    echo "Blocked: $FILE_PATH matches protected pattern '$pattern'" >&2
    exit 2
  fi
done

exit 0
```

Register it as a `PreToolUse` hook. `$CLAUDE_PROJECT_DIR` holds the project root where the session started, so the path resolves from any directory:

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Edit|Write",
        "hooks": [
          {
            "type": "command",
            "command": "\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/protect-files.sh"
          }
        ]
      }
    ]
  }
}
```

The hook only sees the `Edit` and `Write` tools. Claude can still change the file with a shell command, so pair it with an `Edit` deny rule under `permissions.deny`.

## Stop the agent until checks pass

A `Stop` hook runs when Claude tries to end its turn. Exit 2 sends Claude back to work with stderr as the reason. This one from the best practices page blocks the stop until the typecheck passes:

```json
{
  "hooks": {
    "Stop": [
      {
        "hooks": [
          { "type": "command", "command": "pnpm tsc --noEmit 1>&2 || exit 2" }
        ]
      }
    ]
  }
}
```

The compiler output goes to stderr so Claude reads the errors. After eight blocked stops in a row with no tool call between them, Claude Code overrides the next block and ends the turn. This is the in-session version of a [quality gate](/learn/concepts/ai-engineering/quality-gates-for-agent-output). Keep it fast, and leave slow suites to CI.

## Get a desktop notification

A `Notification` hook tells you when Claude waits for your input or a permission decision, so you can work in another window. This one is for macOS. Put it in `~/.claude/settings.json`, because it is your preference and not the project's:

```json
{
  "hooks": {
    "Notification": [
      {
        "matcher": "",
        "hooks": [
          {
            "type": "command",
            "command": "osascript -e 'display notification \"Claude Code needs your attention\" with title \"Claude Code\"'"
          }
        ]
      }
    ]
  }
}
```

On Linux, use `notify-send 'Claude Code' 'Claude Code needs your attention'` as the command. An empty matcher fires on every notification type. Use `permission_prompt` or `idle_prompt` to narrow it.

## Hooks across parallel worktrees

Commit hooks and their scripts in `.claude/settings.json` and `.claude/hooks/`. A new [git worktree](/learn/concepts/git/git-worktrees) checks out tracked files only, so each [parallel Claude Code session](/learn/how-to/how-to-run-multiple-claude-code-sessions) gets the same rules without copying anything.

Two paths matter once a session moves into a worktree. The [worktrees docs](https://code.claude.com/docs/en/worktrees) state that `$CLAUDE_PROJECT_DIR` keeps pointing at the checkout where the session started. The `cwd` field in the hook input follows Claude into the worktree. A hook that formats or checks files must read `cwd`, or it runs against the main checkout instead of the agent's changes.

Treq workspaces are separate working copies too, so the same rule applies. A committed `Stop` hook gives the agent a fast gate during the session. Treq's [Workspace Checks](/docs/concepts/checks) then run your full install, lint, and test workflow per workspace and keep a pass or fail history you read before review.

## Common mistakes

**Hook never fires.** Run `/hooks` and confirm it appears under the right event. Check that the matcher matches the tool name exactly, including case.

**`/hooks` shows nothing.** Check the JSON for trailing commas or comments, which settings files do not allow. Confirm the file path. If the menu says only managed hooks run, your organization has set `allowManagedHooksOnly`.

**Script not executable.** A hook that points at a script file needs `chmod +x`. Without it, the hook fails before your code runs.

**`jq` missing.** The error reads `jq: command not found`. Install `jq`, or parse the input with Python or Node.js.

**Relative script paths.** A hook runs in the current directory, which moves when Claude runs `cd`. Reference scripts as `"$CLAUDE_PROJECT_DIR"/.claude/hooks/name.sh`.

**Expecting `PostToolUse` to block.** The tool already ran, so exit 2 only shows stderr to Claude. Use `PreToolUse` to stop an action.

**Sharing `settings.local.json`.** That file is for you alone. Put hooks the team needs in `.claude/settings.json` and commit it.

**Hook errors in the transcript.** The script exited non-zero. Test it by piping sample input:

```bash
echo '{"tool_name":"Bash","tool_input":{"command":"ls"}}' | ./my-hook.sh
```

**Stop hook runs on every answer.** `Stop` fires whenever Claude finishes responding, including a one-line answer, and not only when a task is done. Keep the check fast.

**Stop hook loops.** Read `stop_hook_active` from the input and exit 0 when it is `true`, so the hook does not block a stop it already triggered.

## Related

- [How to Add a Claude Code MCP Server](/learn/how-to/claude-code-mcp): connect external tools and match them in hooks
- [Quality Gates for Agent Output](/learn/concepts/ai-engineering/quality-gates-for-agent-output): design the checks a hook should run
- [How to Run Multiple Claude Code Sessions](/learn/how-to/how-to-run-multiple-claude-code-sessions): run agents side by side in worktrees
- [How to Review Code with Claude Code](/learn/how-to/claude-code-review): review what the agent produced
- [Claude Code guide](/learn/claude-code): pricing, setup, extensions and comparisons on one page
