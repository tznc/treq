---
sidebar_position: 21
description: Run Cursor agents in parallel, now in Grok Build. Agents Window worktrees, /best-of-n across models, the terminal Agent Dashboard and cloud agents.
---

# How to Run Cursor Agents in Parallel

_Cursor, now Grok Build, runs parallel agents by giving each one its own Git worktree. Start them from the Agents Window, from `/best-of-n` in the editor, or from the terminal's Agent Dashboard._

## Goal

Run several Cursor agents on one repository at the same time without their edits colliding, then pick or merge the results. Cursor was renamed Grok Build on November 30, 2026, so the docs and commands below use the new name.

As of December 9, 2026, every command and setting below comes from the Grok Build docs for [Agents Window worktrees](https://docs.grok.com/build/agents-window/configuration/worktrees), [terminal worktrees](https://docs.grok.com/build/features/worktrees) and [models and pricing](https://docs.grok.com/build/agents-window/models-and-pricing). For the worktree mechanics alone, see [Cursor worktrees](/learn/answers/worktrees/cursor-worktrees).

## Prerequisites

- Grok Build, the former Cursor app, or its terminal app, `grok`
- A Git repository. Worktrees need one
- Premium or above if you want cloud agents. Plus and Free do not include them

## Can Cursor run several agents at once?

Yes. Grok Build's docs say to use worktrees "when you want to start several agents on the same repo without conflicts." Each agent gets its own checkout, files and dependencies, while your main checkout stays untouched. You can start agents from the Agents Window, the editor or the terminal, and all of them draw from one weekly usage pool.

## How do you start parallel agents in the Agents Window?

Start each agent in a worktree, or move a running agent into one. Grok Build creates a separate checkout for that agent. The docs note that this UI worktree feature exists only in the Agents Window. Repeat for each task you want to run at once, then review each agent's changes before you merge them.

To install dependencies or copy `.env` into each new worktree, add a setup script in `.cursor/worktrees.json`, as [Cursor worktrees](/learn/answers/worktrees/cursor-worktrees) shows.

## How do you run one task across several models?

Use `/best-of-n` in the editor. It runs the same task across several models at once, each in its own worktree. Use it to compare models on one prompt or to try several approaches. It does not merge anything back: you pick the result you want and apply it yourself.

```text
/best-of-n sonnet,opus,composer fix the flaky logout test
```

Third-party models such as Sonnet and Opus need Premium or above, and every request to them bills at the model's API price from prepaid credit.

## How do you run parallel agents from the terminal?

The terminal app starts each session in a worktree with `-w`. `Ctrl+W` opens the New Worktree dialog on the welcome screen, and sends agents into worktrees from the Agent Dashboard. Inside a session, `/fork --worktree` forks the current session into a new worktree.

```bash
grok -w "refactor module X"
grok --worktree=feat "add the export endpoint"
grok -w --ref main "fix the flaky test"
grok worktree list
grok worktree rm <id>
```

Each terminal worktree starts from your current `HEAD`, including uncommitted changes, unless you pass `--ref`. Subagents can also ask for worktree isolation when the parent agent hands out parallel work.

## What limits apply to parallel Cursor agents?

Two limits matter. The editor keeps at most 25 worktrees per machine by default, set by `cursor.worktreeMaxCount`, and its cleanup does not check `git status`. Usage is the other: every agent draws from one weekly pool, so four agents spend it about four times as fast as one.

Commit or push work before an editor worktree falls outside the cap, or it can be deleted with uncommitted changes. Terminal worktrees are safer: automatic cleanup skips any worktree with uncommitted changes, unpushed commits or a running process. [Cursor pricing](/learn/guides/cursor-pricing) covers the weekly pool and what each plan includes.

## Verify

1. Run `git worktree list` in the main checkout. Each running agent should have its own path.
2. Run `git status` in your main checkout. It should show none of the agents' edits.
3. After an agent finishes, read its diff in its worktree before you merge or apply it.

## How does Treq run Cursor agents in parallel?

Treq starts Cursor Agent as one of its supported agents, in plan or edit mode, one agent per [workspace](/docs/concepts/workspaces). Each workspace is a separate working copy under `.treq/workspaces/`, so you do not need Cursor's worktree option inside Treq. You review each diff in Treq, and dependent workspaces stack and rebase when a lower one changes.

From the [CLI](/docs/reference/cli), `treq agent start <branch> "<prompt>" -a cursor` starts the same agent. Cursor Agent signs in with your own account, so its usage counts against your own Grok Build pool. See [agent sessions](/docs/concepts/agent-sessions) for what each mode passes to the agent.

## Next Steps

- [Cursor worktrees](/learn/answers/worktrees/cursor-worktrees): where each surface keeps its worktrees and how cleanup works
- [How to run multiple Claude Code sessions](./how-to-run-multiple-claude-code-sessions.md): the same setup for Claude Code
- [Run parallel agents in OpenCode and Zed](./run-parallel-agents-in-opencode-and-zed.md): parallel agents in two other tools
- [Best tools for running AI coding agents in parallel](/compare/best-parallel-agent-tools): apps that manage several agents at once
