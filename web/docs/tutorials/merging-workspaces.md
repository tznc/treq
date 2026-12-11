---
sidebar_position: 6
description: Merge a Treq workspace back into your main branch once its changes are committed, reviewed, and ready to land.
---

# Merging Workspaces

_How to bring completed workspace changes back into your main branch._

Merge a workspace after its changes are [committed](/docs/concepts/commit-management), [reviewed](/docs/concepts/changes-and-reviews), and ready to land. Treq keeps each [workspace](/docs/concepts/workspaces) on its own branch, so merging is the point where that isolated work becomes part of your main repository history.

## Before You Merge

Open the workspace and confirm there are no unexpected uncommitted changes. Commit anything that should be included, then run the relevant tests from the workspace terminal. The merge lands the commits listed in the preview.

If the branch is shared with a remote, [push it](/docs/how-to/pushing-to-remote) before review or merge so collaborators can see the same commits.

## What a Merge Does to the Workspace

A merge lands the workspace's branch in its target branch, then removes the workspace. Treq deletes the workspace's directory under `.treq/workspaces/` and its record, so it leaves the sidebar. The branch's commits stay in the target branch.

The target branch is the workspace's own target: `main` for most workspaces, or the parent branch when the workspace is stacked. The preview header shows it as `branch → target`. Workspaces stacked on the merged one move onto a new base, and the preview lists each one as `child is retargeted onto main (was parent)`.

## Open the Merge Preview

Click **Merge…** in the workspace header. The **Merge preview** page opens. It shows:

- the branch and its target, such as `fix-search → main`
- **What lands where**, a sentence such as `fix-search lands in main.`
- the commits and files that will land
- the commit message box and the merge button

When the workspace has an open pull request, the page also offers **Locally** and **On GitHub (#N)**. Pick one before you confirm. The two paths are described below.

## Merge Locally

Choose **Locally**, or use the page as it opens when there is no open pull request.

1. Pick a strategy from the menu next to the merge button: **Create a merge commit**, **Squash and merge**, or **Rebase and merge**. The button reads **Confirm merge**, **Squash and merge**, or **Rebase and merge** to match.
2. Edit the commit message. Merge and squash need one. Rebase keeps the original commit messages.
3. If the page shows **Push main to origin after merging**, tick it to push the target branch. The label names your target branch. Without it, the merge stays on your machine.
4. If the workspace is stacked, the **Merge the whole stack** switch lands it together with every workspace it is stacked on, into the stack's root branch.
5. Click the merge button.

Treq merges the branch into the target branch in your local repository and moves your home checkout to the target branch. It then removes the workspace and shows **Workspace merged**, **Workspace squashed**, or **Workspace rebased**. If you did not push, push the target branch later to share the merge.

## Merge on GitHub

Choose **On GitHub (#N)**. This merges the pull request on GitHub with `gh`, so it needs an authenticated GitHub CLI.

1. Pick a strategy from the menu. It lists only the methods the GitHub repository allows. The button reads **Merge on GitHub**, **Squash and merge on GitHub**, or **Rebase and merge on GitHub**.
2. Edit the commit message, or leave it empty to keep GitHub's default.
3. Read the warnings. Treq warns when the pull request is a draft, has conflicts on GitHub, is blocked by required checks or reviews, has failing checks, is behind its base, or targets a different branch than the workspace.
4. Click the merge button.

GitHub merges the pull request. Treq then fetches, moves the local target branch to match origin, removes the workspace, and shows **Pull request merged**. If GitHub refuses the merge, nothing changes locally.

If the pull request was already merged on GitHub, the page shows **Sync merged PR** instead. It updates the target branch from origin and removes the workspace.

## Handling Conflicts

**Merge…** is disabled while the workspace has conflicted files. Its tooltip reads **Resolve conflicts to merge** with the number of conflicts. Resolve them in the workspace first: open the affected files, resolve the conflict markers, and commit the resolution. Git's [zdiff3](/learn/concepts/git/zdiff3) conflict style can make those markers easier to read before you edit. For agent-driven stacks, see [How to Fix Merge Conflicts Created by Coding Agents](/learn/how-to/merge-conflicts-with-coding-agents).

For large conflicts, pause and make sure the target branch is up to date before continuing. Pull the latest main branch, resolve conflicts in the workspace, and retry once tests pass.
