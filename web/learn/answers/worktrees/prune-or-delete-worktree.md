---
sidebar_position: 7
description: "Delete a Git worktree with git worktree remove, then git branch -d. Use git worktree prune if the folder is already gone. Covers remove all and errors."
---

# Git Worktree Prune or Remove: Delete a Worktree Cleanly

_Use `git worktree remove` to delete a worktree you still have. Use `git worktree prune` to clean up after a worktree folder you already deleted._

## The Fix

Delete a worktree and its directory, then its branch if you no longer need it. Keep this order, because Git refuses to delete a branch that a worktree still uses:

```bash
git worktree remove ../repo-feature
git branch -d feature
```

If you already ran `rm -rf` on the folder, Git still lists it as `prunable`:

```text
/src/repo       54d33c8 [main]
/src/quick-fix  54d33c8 [quick-fix] prunable
```

Preview the cleanup, then run it:

```bash
git worktree prune --dry-run -v
git worktree prune -v
```

```text
Removing worktrees/quick-fix: gitdir file points to non-existent location
```

## Remove vs Prune

| | `git worktree remove <path>` | `git worktree prune` |
|---|---|---|
| Use when | The worktree directory still exists | The directory is already gone |
| Deletes the directory | Yes | No, there is nothing left to delete |
| Deletes the record in `.git/worktrees/` | Yes | Yes, for every missing worktree |
| Deletes the branch | No | No |
| Skips locked worktrees | Yes, unless you pass `-f` twice | Yes |

Neither command deletes the branch. After a prune, `git branch --list quick-fix` still shows `quick-fix`. Delete it with `git branch -d`, or `-D` if it has unmerged commits.

`git gc` also prunes stale worktree records once they are older than `gc.worktreePruneExpire`, which defaults to three months. Run `git worktree prune` when you want the entry gone now.

## Remove All Worktrees

`git worktree remove` takes one path at a time. Pass two and it prints its usage message. This loop removes every worktree except the main one:

```bash
git worktree list --porcelain | sed -n 's/^worktree //p' | tail -n +2 |
  while IFS= read -r wt; do git worktree remove "$wt"; done
```

Git lists the main worktree first, so `tail -n +2` skips it. A worktree with uncommitted work stops with an error and stays in place, and the loop moves on to the next one. The branches remain.

## Prune Not Working

`git worktree prune` prints nothing and removes nothing in three cases:

- **The folder still exists.** Prune only clears records for missing folders. Use `git worktree remove`.
- **The worktree is locked.** Check with `git worktree list --verbose`, then run `git worktree unlock <path>` and prune again.
- **You passed `--expire`.** `git worktree prune --expire 1.week.ago` keeps any record newer than a week. Plain `git worktree prune` has no such limit.

## Why It Fails

`remove` refuses a worktree with uncommitted work:

```text
fatal: '../repo-feature' contains modified or untracked files, use --force to delete it
```

Commit or copy what you need, then add `--force`. A locked worktree needs `git worktree unlock` first, or `-f -f`. [Remove a locked Git worktree](./remove-locked-worktree.md) covers that case. `remove` also refuses the main worktree with `fatal: '.' is a main working tree`.

If the path is wrong, Git answers:

```text
fatal: 'feature' is not a working tree
```

This often means you passed the branch name. `remove` takes the folder, so copy the path from `git worktree list`.

A worktree with initialized submodules fails with a different message:

```text
fatal: working trees containing submodules cannot be moved or removed
```

Commit and push the work inside each submodule, then run `git worktree remove --force <path>`.

If you moved a worktree folder instead of deleting it, Git marks the old path `prunable` too. Do not prune it. Run `git worktree repair <new-path>` to reconnect it.

## How Treq Handles It

Deleting a [workspace](/docs/concepts/workspaces) in Treq drops the workspace, its directory and its local metadata in one step. There is no stale entry to prune afterward. See [Managing Workspaces](/docs/tutorials/managing-workspaces).

## Related

- [Remove a locked Git worktree](./remove-locked-worktree.md)
- [How to use git worktree add](./git-worktree-add.md)
- [What are Git Worktrees?](/learn/concepts/git/git-worktrees)
