---
sidebar_position: 1
title: "Restore a Deleted Branch on GitHub or in Git"
description: Restore a deleted GitHub branch with the Restore branch button on its pull request, or recover a deleted Git branch locally from git reflog.
---

# Restore a Deleted Branch on GitHub or in Git

_On GitHub, open the branch's closed pull request and click **Restore branch**. In a local repository, find the branch's last commit with `git reflog` and run `git branch <name> <sha>`. Deleting a branch removes only its name, so its commits are still there to point at._

## The Fix

**On GitHub, if the branch had a pull request**, open the repository's **Pull requests** tab, click **Closed**, and open the pull request. Near the bottom of the page, click **Restore branch**. GitHub recreates the branch at the pull request's last head commit. You need write access to the repository.

**On GitHub, if the branch had no pull request**, list recent branch deletions. Copy the `before` SHA of the right entry and create the branch again at that commit:

```bash
gh api "repos/{owner}/{repo}/activity?activity_type=branch_deletion" \
  --jq '.[] | {ref, before, timestamp}'
gh api repos/{owner}/{repo}/git/refs \
  -f ref=refs/heads/feature/login \
  -f sha=<before>
```

**In a local repository**, `git branch -D` prints the tip it removed, such as `Deleted branch feature/login (was d2ea1df).` Recreate the branch at that hash. If the message is gone, find the hash in the `HEAD` reflog first:

```bash
git reflog
git branch feature/login d2ea1df
```

The sections below cover each case in more detail, plus the fallbacks when the first step finds nothing.

## Restore a Deleted Branch on GitHub

The **Restore branch** button appears only for the head branch of a closed or merged pull request. It does not appear while an open pull request uses the branch. GitHub documents it in [Deleting and restoring branches in a pull request](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-branches-in-your-repository/deleting-and-restoring-branches-in-a-pull-request).

From the command line, read the head commit from the pull request and create the ref with the [Create a reference](https://docs.github.com/en/rest/git/refs#create-a-reference) endpoint:

```bash
gh pr view 123 --json headRefName,headRefOid
gh api repos/{owner}/{repo}/git/refs \
  -f ref=refs/heads/feature/login \
  -f sha=<headRefOid>
```

The endpoint needs the full 40-character SHA and a ref that starts with `refs/`. Inside a clone, `gh` fills in `{owner}` and `{repo}` from the current repository.

GitHub also exposes every pull request's head commit as `refs/pull/<number>/head`, even after the branch is gone. You can fetch it and push it back as a branch, as described in [Checking out pull requests locally](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/checking-out-pull-requests-locally):

```bash
git fetch origin pull/123/head:feature/login
git push -u origin feature/login
```

## Where Deleted Branches Show Up on GitHub

The branches page does not list deleted branches. You open it from the branch dropdown with **View all branches**, and its **Yours**, **Active**, **Stale** and **All** views cover only branches that exist now.

The record of a deletion is in the **Activity** view. Open it from the **Activity** link on the repository's main page, then pick **Branch deletions** in the **All activity** menu. Each entry shows who deleted the branch and when. Click **Compare changes** in the entry's menu to see its commits. The `activity` REST endpoint in the fix returns the same history with the SHAs: `ref` is the branch name, and `before` is the commit it pointed at when it was deleted. Both are documented in GitHub's [Using the activity view](https://docs.github.com/en/repositories/viewing-activity-and-data-for-your-repository/using-the-activity-view-to-see-changes-to-a-repository) and [List repository activities](https://docs.github.com/en/rest/repos/repos#list-repository-activities), checked December 5, 2026.

Merged pull requests are the other common source. When **Automatically delete head branches** is on in the repository's settings, GitHub deletes each head branch as its pull request merges. Those branches all stay restorable from their pull requests.

## Recover a Deleted Branch Locally

Try these in order. Each step covers a less common case than the one before it.

1. **Read the delete message.** If `Deleted branch feature/login (was d2ea1df).` is still in your terminal, run `git branch feature/login d2ea1df` and stop.
2. **Check for a remote-tracking ref.** If the branch was pushed and you have not fetched with `--prune` since, `origin/feature/login` still points at the pushed tip. Run `git branch feature/login origin/feature/login`.
3. **Search the `HEAD` reflog.** Run `git reflog`. A line such as `checkout: moving from feature/login to main` marks the moment you left the branch, and its hash is the branch tip at that point. Run `git switch -c feature/login <hash>`.
4. **Search unreachable commits.** If the branch was never checked out in this [clone](/learn/concepts/git/git-worktrees-vs-clones), the reflog has no record of it. Run `git fsck --lost-found --no-reflogs`. Git prints each `dangling commit <sha>` and writes the hashes to `.git/lost-found/commit/`. Inspect candidates with `git log --oneline -5 <sha>`, then run `git branch <name> <sha>` on the right one.

Check the result with `git log --oneline -5 feature/login` before you build on it. To put the branch back on GitHub, push it with `git push -u origin feature/login`, or push a bare SHA with `git push origin <sha>:refs/heads/feature/login`.

## Why It Happens

A branch is a ref, a name that points at a commit. `git branch -D`, `git push --delete` and GitHub's delete button all remove the name, not the commits. Locally, the objects stay in the database until `git gc` prunes unreachable commits. The branch's own log under `.git/logs/refs/heads/` disappears with the name, so recovery depends on another record of the tip: the delete message, the [`HEAD` reflog](/learn/concepts/git/git-reflog), or a remote-tracking ref.

On GitHub, the pull request is that record. GitHub keeps the commits of every pull request, so a pull request still knows its head commit after the branch is gone. The Restore branch button and the `git/refs` call both put a new name on that commit. A branch pushed straight to GitHub with no pull request has no button, so the Activity view or a clone is the only record of its tip.

## When Recovery Fails

These cases leave no record of the tip:

- The branch existed only on GitHub, had no pull request, and no clone ever fetched it.
- The reflog entry expired and `git gc` pruned the unreachable objects. Unreachable reflog entries default to about 30 days under `gc.reflogExpireUnreachable`.
- The commits lived only in a fork that its owner deleted, with no pull request into your repository.

Act before retention windows lapse. After a prune, the tip is gone from that clone, and only another clone or GitHub can supply it.

## Related

- [What is the Git Reflog?](/learn/concepts/git/git-reflog): how Git records where each ref pointed
- [Worktree or Clone to Review a Pull Request?](../worktrees/worktree-or-clone-to-review-a-pr.md): check out a pull request head with `pull/<n>/head`
- [Squash Git Commits](/learn/how-to/squash-git-commits): rewrite history, then find old commits again in the reflog
- [Discarding Changes](/docs/how-to/discarding-changes): Treq's Undo for discarded working-copy edits
