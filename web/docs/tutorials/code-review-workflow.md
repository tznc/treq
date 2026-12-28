---
sidebar_position: 5
description: "Review code in a Treq workspace: read the diff, add inline comments, load GitHub review threads, and send feedback to a coding agent."
---

import ThemeAwareImage from '@site/src/components/ThemeAwareImage';

# Code Review Workflow

_How to review code using Treq's built-in review tools._

Treq has two kinds of review. A local review happens in a [workspace](/docs/concepts/workspaces)'s **Changes** tab. Its comments stay on your machine until you copy them or send them to a coding agent. A GitHub pull request review happens on a pull request's review screen. Its comments are drafts until you submit them, and then Treq posts them to GitHub.

## Local Review in the Changes Tab

### Open the Diff

Open the workspace and click the **Changes** tab. The file list shows each changed file, and the diff shows its hunks. Tick **Viewed** in a file's header to mark it as read.

To review someone else's branch, create a workspace from it first. In the **New Workspaces** dialog, type the branch name or the pull request link on its own line. See [Changes and Reviews](/docs/concepts/changes-and-reviews) for how Treq loads the diff.

### Add a Comment

1. Hover a line in the diff and click the **+** on the edge of the line-number gutter. Drag in the gutter first to comment on several lines.
2. Type the comment. On a line comment, **Suggest change** inserts the selected lines as a suggestion block you can edit.
3. Click **Add comment**.

You can also right-click a line and choose **Add comment**, or use the comment button in a file's header for a comment on the whole file.

The comment joins the workspace's pending review. Treq saves it on your machine and does not post it to GitHub. A bar above the diff counts the pending comments and shows **Start review**, **Discard pending comments…**, and **Finish review**.

<ThemeAwareImage
  src="/img/docs/review-local-comment.png"
  alt="Changes tab with a pending local review comment under a changed line in api/src/search.ts, and the 1 comment pending bar with Start review and Finish review"
  caption="A local comment stays in Treq until you finish the review or send it to an agent."
/>

### Finish the Review

Click **Finish review**. The **Finish your review** popover lists how many comments will be submitted and has a box for a summary. Choose what happens to the comments:

- **Copy** puts the review on the clipboard as Markdown. The comments stay pending.
- **Plan** starts a new agent session in plan mode with the review as its prompt.
- **Edit** starts a new agent session that can edit files, with the review as its prompt.

Tick **Send to idle agent if one is available** to send the review to an agent in this workspace that is waiting for input, not a new session. After **Plan** or **Edit**, the sent comments stay on the diff, marked as sent, until you resolve them. **Discard pending comments…** deletes the pending review instead.

### Let an Agent Review First

**Start review** starts a review agent on the workspace's diff. Its comments appear inline as cards. Each card has **Send to agent**, **Resolve**, and **Delete**, plus **Apply** when the comment suggests a replacement.

### Review One Commit

To comment on a single commit, open the **Commits** tab, expand the commit, and click the **+** next to a line of its diff. The comment box has **Plan** and **Edit**, which send that one comment straight to a new agent session. The comment does not join the pending review.

### GitHub Threads in a Workspace

If the workspace branch has an open [GitHub pull request](/docs/concepts/github-integration), the **Changes** tab also shows its review threads on the matching lines. **Quote** copies a GitHub comment into a new local comment, so you can send it to an agent. Quoting does not reply on GitHub. **Resolve** on a GitHub thread resolves that thread on GitHub.

An agent that works through the threads can draft a reply to each one with `treq agent-review reply`. The draft opens in a reply box under its thread and is not on GitHub yet. Edit it, then click **Send reply** or **Send & resolve** to post it, or **Discard draft** to delete it.

## GitHub Pull Request Review

### Open the Pull Request

Open **GitHub** in the sidebar, go to **Pull requests**, and select the pull request. Click **Review changes**. The review screen shows the changed files on the left and the diff on the right.

### Add a Comment

Add a comment the same way as in a local review: click the **+** in the gutter, type, and click **Add comment**. The comment is saved as a draft on your machine. It is not on GitHub yet.

To answer an existing thread, click **Reply** under it, type in the **Reply on GitHub…** box, and click **Send reply**. A reply posts to GitHub right away.

### Submit the Review

1. Click **Finish review** in the header. The button shows the number of drafts, such as **Finish review (3)**.
2. The **Finish your review** popover says how many pending comments will be posted to GitHub. Add a summary if you want one.
3. Choose **Comment**, **Approve**, or **Request changes**. **Request changes** needs a summary or at least one comment.
4. Click **Submit review**.

Treq posts the drafts and the summary to GitHub as one review and shows **Review submitted**. Drafts whose lines no longer match the diff are outdated. They stay as drafts and are not posted. On your own pull request, GitHub allows only **Comment**, so **Approve** and **Request changes** are disabled.

**AI review** in the header starts an agent that reviews the pull request.

## Create the Pull Request

When the workspace is ready for a remote review, use **Create PR** in the workspace header or **Commit and create PR** from the commit control in the **Changes** tab. See [Creating and Viewing Pull Requests](/docs/how-to/creating-and-viewing-pull-requests).

## Testing Locally

Since the workspace contains the actual code, you can run it during review. Open a terminal session, install dependencies if needed, run the application, and execute tests. Finding bugs locally is more valuable than catching them after merge.

## Tips

Review commit-by-commit to understand the development progression, or view the cumulative diff for small changes. Establish team guidelines for response times and approval requirements. Be constructive in feedback: suggest solutions, not just problems.

## Keyboard Shortcuts

These work while the diff in the **Changes** tab has focus.

| Key | Action |
| --- | --- |
| `Up` / `Down` | Move the line cursor |
| `Shift+Up` / `Shift+Down` | Extend the selection within the file |
| `Home` / `End` | Jump to the first or last line |
| `Left` | Open the comment box on the selected lines |
| `Enter` | Edit the comment on the current line |

## Next Steps

- [Changes and Reviews](/docs/concepts/changes-and-reviews)
- [Creating and Viewing Pull Requests](/docs/how-to/creating-and-viewing-pull-requests)
- [GitHub Integration](/docs/concepts/github-integration)
- [Committing Changes](/docs/tutorials/committing-changes)
