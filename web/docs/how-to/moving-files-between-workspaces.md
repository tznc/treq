---
sidebar_position: 4
description: Move uncommitted changes from one Treq workspace to another when work started in the wrong place or belongs on another branch.
---

import ThemeAwareImage from '@site/src/components/ThemeAwareImage';

# Moving Files Between Workspaces

_How to transfer uncommitted changes from one workspace to another._

Use this when you started work in the wrong workspace, want to split changes into multiple branches, or realize changes belong elsewhere.

## What a Move Does

A move takes each selected file out of the source workspace and puts it in the destination workspace as an uncommitted change. Treq copies the whole file to the destination, then restores the source's copy to its last committed version. After the move, the edits exist only in the destination.

The moved file replaces the destination's copy. If the destination already had its own uncommitted edits to that file, the move overwrites them. Commit or move those edits first.

## Move Files to Another Workspace

1. Open the source workspace's **Changes** tab.
2. In the **Changes** list, select the files. Use `Cmd/Ctrl+Click` to add files or `Shift+Click` to pick a range. Files in the **Selected** list do not offer a move, so move them back to **Changes** first.
3. Right-click a selected file, choose **Move to workspace…**, then choose the destination workspace.

   <div style={{maxWidth: 449, margin: '0 auto'}}>
   <ThemeAwareImage
     src="/img/docs/move-to-workspace-menu.png"
     alt="Changes list context menu with the Move to workspace submenu open, listing main, saved-searches-api, saved-searches-db and saved-searches-ui"
     caption="The Move to workspace… submenu lists the repository's other workspaces."
   />
   </div>

4. Read the confirmation. It names the destination and says the changes will be removed from the current workspace. Click **Move** to confirm.

   <div style={{maxWidth: 550, margin: '0 auto'}}>
   <ThemeAwareImage
     src="/img/docs/move-to-workspace-confirm.png"
     alt="Dialog titled Move 1 file to saved-searches-ui? with a Move button"
     caption="Check the destination in the title before you click Move."
   />
   </div>

Treq shows a **Files moved** notification. The move has no **Undo** action.

The arrow button in the list header does something different. It opens the new workspace dialog and splits the selected files into a new workspace. To send them to a workspace that already exists from that dialog, tick **Move to existing workspace instead** and pick the **Target workspace**.

Only uncommitted changes move this way. To move [committed changes](/docs/concepts/commit-management), see [Move a Commit](#move-a-commit).

## Recovery

If you moved the wrong files, move them back:

1. Open the destination workspace's **Changes** tab.
2. Select the same files, right-click, and choose **Move to workspace…**, then the original workspace.
3. Click **Move** to confirm.

The files return to the source workspace as uncommitted changes. The destination's copies go back to their last committed version. Edits the destination had to those files before the first move do not come back, because the first move overwrote them.

Do not discard the files in the destination. The destination holds the only copy of the edits, and **Undo** on a discard restores them there, not in the source. Do not use `git stash` or the [git reflog](/learn/concepts/git/git-reflog) either, because the edits were never committed.

## Move a Commit

To move committed work, open the source workspace's **Commits** tab, click **Move** on the commit, and choose **Move to new workspace** or **Move to existing workspace**. Both open the new workspace dialog with the commit selected. For an existing workspace, tick **Move to existing workspace instead** and pick the **Target workspace**.

Treq applies the commit's files to the destination as uncommitted changes and abandons the commit in the source. Commit them in the destination to keep a named commit there. To undo a commit move, move the files back to the source as described in [Recovery](#recovery), then commit them again.
