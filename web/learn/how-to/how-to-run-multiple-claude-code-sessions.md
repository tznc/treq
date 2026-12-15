---
sidebar_position: 10
description: Run multiple Claude Code sessions in parallel with separate git worktrees or Treq workspaces so agents do not share a checkout.
---

# How to Run Multiple Claude Code Sessions

_Start several Claude Code agents at once without sharing one working directory._

## Goal

Run two or more Claude Code sessions on the same repository, each on its own branch and working copy, then review and merge their results independently.

## Prerequisites

- A Git repository with a clean or committed `main`
- Claude Code installed and available as `claude` on your `PATH`
- Enough disk for one dependency install per worktree

## CLI-first setup with git worktrees

Fetch current `main`, then create one [worktree](/learn/concepts/git/git-worktrees) per task:

```bash
git fetch origin

git worktree add -b agent/payments-retry ../repo-payments-retry origin/main
git worktree add -b agent/search-filters ../repo-search-filters origin/main

git worktree list
```

Install dependencies in each worktree if the project needs them:

```bash
npm install --prefix ../repo-payments-retry
npm install --prefix ../repo-search-filters
```

Start Claude Code inside each directory, in separate terminal tabs:

```bash
cd ../repo-payments-retry
claude

# other tab
cd ../repo-search-filters
claude
```

Give each session one task, the files it may change, and the tests it must run. Do not point two sessions at the same directory.

When a session finishes, check what it changed and what it committed before you push:

```bash
cd ../repo-payments-retry
git status
git diff            # unstaged edits
git diff --cached   # staged edits
git log --oneline origin/main..HEAD   # commits the agent already made
```

`git push` sends commits only. Edits that are still unstaged or staged stay on your machine. Stage and commit the changes you want in the PR. If the agent already committed them, review those commits with `git show <commit>` before you push:

```bash
git add src/payments/
git commit -m "Retry failed payment captures"
git push -u origin agent/payments-retry
```

Open a pull request, review it, and only then start another large task for the same reviewer.

If you would rather manage sessions in windows than terminal tabs, [Claude Code GUI options](/compare/claude-code-gui) compares the desktop apps that create the worktrees for you.

## Setup with Treq workspaces

In Treq, create one workspace per task from the dashboard. Each workspace gets a directory under `.treq/workspaces/` and its own bookmark. Start a Claude Code session from the workspace so the process inherits that working directory.

See [Agent Sessions](/docs/concepts/agent-sessions) and [Workspaces](/docs/concepts/workspaces).

## Common failure cases

**Both sessions share the home checkout.** Symptoms include interleaved edits, unexpected `git status`, and agents fighting over the same file. Fix by moving each session into its own worktree before continuing.

**Same branch checked out twice.** Git blocks a second worktree on the same local branch with [`fatal: branch is already used by worktree`](/learn/answers/worktrees/branch-already-used-by-worktree). Use unique branch names per session.

**Stale base after the other PR merges.** Rebase the remaining worktree:

```bash
git -C ../repo-search-filters fetch origin
git -C ../repo-search-filters rebase origin/main
```

**Orphan worktree after a killed terminal.** Remove or prune it:

```bash
git worktree remove ../repo-payments-retry
# or, if the directory is already gone:
git worktree prune
```

**Review queue overflow.** Cap concurrent sessions to what you can review the same day. Unused finished branches go stale and create conflicts later.

## Cleanup

```bash
git worktree remove ../repo-payments-retry
git worktree remove ../repo-search-filters
git branch -d agent/payments-retry agent/search-filters
```

## Related

- [Run Coding Agents in Git Worktrees](/learn/git-worktrees-for-ai)
- [Parallel Coding Agents Without Branch Chaos](/learn/parallel-coding-agents)
- [Run Parallel Agents in OpenCode and Zed](./run-parallel-agents-in-opencode-and-zed.md)
- [Git Worktrees vs Clones](/learn/concepts/git/git-worktrees-vs-clones)
- [Setting Up Claude Code](/learn/tutorials/setting-up-claude-code)
- [Run Claude Code on a Remote Machine over SSH](./claude-code-remote-ssh.md)
- [How to Use Claude Code Hooks](/learn/how-to/claude-code-hooks)
- [How to Add a Claude Code MCP Server](/learn/how-to/claude-code-mcp)
- [Claude Code Guide](/learn/claude-code)
