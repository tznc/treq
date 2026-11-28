---
sidebar_position: 14
description: Review a pull request or local diff with Claude Code, run the review in a separate worktree, and decide what to check yourself.
---

# How to Review Code with Claude Code

_Use Claude Code as a first-pass reviewer on a diff, then spend your own attention on the parts it cannot judge._

## Goal

Run a Claude Code review on a pull request or a local diff without touching your working checkout. Then turn its findings and your own into feedback the author can act on.

## What Claude Code offers for review

As of November 2026, Claude Code documents two separate review paths. These features change often, so check the [Claude Code code review docs](https://code.claude.com/docs/en/code-review) for current details.

| Path | Where it runs | What it reviews |
| --- | --- | --- |
| `/code-review` command | Your terminal, in a Claude Code session | The branch's commits ahead of upstream plus uncommitted changes, or a file, branch, PR number, or ref range you name |
| Managed Code Review | Anthropic's service, through the Claude GitHub App | Pull requests on GitHub, with comments posted inline on the PR |

The managed service is a research preview for Team and Enterprise plans. To run the review in your own CI, use the Claude Code GitHub Actions integration instead. Both paths read a `CLAUDE.md` or `REVIEW.md` file in the repository, so write your review rules there once.

## Review in a separate worktree

Do not run a review in the checkout where you write code. The review may run tests, install dependencies, or check out the PR branch, and each of those disturbs your own work. A Git worktree gives the PR branch its own directory that shares the same repository:

```bash
git fetch origin pull/123/head:pr-123
git worktree add ../review-pr-123 pr-123
cd ../review-pr-123
claude
```

Inside the session, run `/code-review`. When you finish, remove the directory with `git worktree remove ../review-pr-123`. To decide when a clone fits better, see [worktree or clone to review a PR](/learn/answers/worktrees/worktree-or-clone-to-review-a-pr).

## Delegate the mechanical checks

Claude Code reads every line of a large diff without getting tired. Give it the checks that need coverage more than judgment:

- Missed error paths, unchecked inputs, and off-by-one bugs
- Tests that do not exercise the changed code
- Drift from conventions written in `CLAUDE.md` or `REVIEW.md`
- Dead code, leftover debug output, and unrelated edits

Treat each finding as a claim to verify, not a verdict. Open the line it cites and confirm the bug exists before you pass it on.

## Check these yourself

The model sees the diff and the repository. It does not know why the change exists or what your team decided last month. Keep these checks for yourself:

- Does the PR solve the problem the task described?
- Is the change the right size, or did it grow past its scope?
- Does a migration, API change, or permission change carry risk the tests do not cover?
- Would you accept this design if a teammate proposed it?

A diff written by an agent and reviewed by an agent can share one wrong assumption. The [checklist for AI-generated PRs](/learn/how-to/review-ai-generated-prs) covers that case in detail. The [AI code review workflow](/learn/workflows/ai/ai-code-review) shows how to split the work between you and the model.

## How Treq fits

Treq gives each branch its own workspace, so the review never runs in your working copy. Create a workspace from the PR branch and open its Review tab. The diff shows GitHub review threads on matching hunks, and you can run Claude Code in the workspace terminal for a first pass. Leave inline comments on the lines you want changed, then send them to the Agent Terminal, where the agent works through them as instructions. The [code review workflow tutorial](/docs/tutorials/code-review-workflow) walks through each step.

## Next Steps

- [How to run multiple Claude Code sessions](/learn/how-to/how-to-run-multiple-claude-code-sessions): run the author and reviewer agents side by side
- [Fix merge conflicts from coding agents](/learn/how-to/merge-conflicts-with-coding-agents): resolve conflicts after review feedback lands
- [Changes and reviews](/docs/concepts/changes-and-reviews): how Treq models the diff you review
