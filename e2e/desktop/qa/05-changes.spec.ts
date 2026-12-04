// The Changes tab: the stacked workspace's conflict card and its Resolve
// popover, a committed file's diff with an inline comment added and
// edited, the review bar, the search bar, and the commit box with its
// split-button menu on a workspace with uncommitted edits.
//
// File rows and a diff line's comment button are not observable, so those
// steps click a fixed point (the landing capture's, for this seed and the
// 1400x900 window); each then waits on an observable result.
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, mod, openTab, openWorkspace, settle } from "./helpers.ts";

/** alerting.ts in feat/alerting-logs's Uncommitted list. */
const SELECTED_ROW = { x: 330, y: 297 };

test.describe.configure({ mode: "serial" });

/** Comments on the diff line at `y` through its gutter's add button. */
async function commentOnLine(page: Page, y: number, text: string, shot?: string) {
  await page.mouse.move(800, y);
  await page.mouse.move(645, y, { steps: 4 });
  await page.mouse.click(645, y);
  const input = page.getByRole("textbox", { name: "Add a comment…" });
  await expect(input).toBeVisible();
  await input.fill(text);
  if (shot) {
    await capture(page, {
      name: shot,
      title: "Inline comment box on a diff line",
      expectations: [
        "Comment box opens under the clicked line, full width of the diff",
        "Cancel and Add Comment buttons aligned right",
      ],
    });
  }
  await page.getByRole("button", { name: "Add comment", exact: true }).click();
  await expect(input).toHaveCount(0);
}

test("changes: conflict card and resolve popover", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Changes");
  await capture(page, {
    name: "05-changes-overview",
    title: "Changes tab: conflicts and committed files",
    expectations: [
      "File list: Conflicts (Home.tsx, C) above Committed 3 (A/A/M badges)",
      "Review bar: '0 comments pending', Start Review, Reset, red Resolve conflicts…",
      "No commit box: Changes 0 holds 'No changes' between Conflicts and Committed",
    ],
  });
  await page.mouse.move(330, 183, { steps: 4 }); // Home.tsx under Conflicts
  await settle(page, 500);
  await capture(page, {
    name: "05-changes-file-row-hover",
    title: "Changes tab: a hovered file row",
    rest: false,
    expectations: [
      "Hovered Home.tsx row fills with the same grey tint as a hovered sidebar row",
      "No shadow or border appears around the hovered row",
    ],
  });
  await page.mouse.click(330, 183); // Home.tsx under Conflicts
  await settle(page, 1500);
  await capture(page, {
    name: "05-changes-conflict-card",
    title: "Changes tab: conflict card for Home.tsx",
    expectations: [
      "Both sides of the conflict shown with clear labels and colours",
      "Add comment / resolution note controls aligned",
    ],
  });
  const resolve = page.getByRole("button", { name: "Resolve conflicts…" });
  await resolve.click();
  await expect(page.getByRole("button", { name: "Plan" })).toBeVisible();
  await settle(page, 600);
  await capture(page, {
    name: "05-changes-resolve-popover",
    title: "Resolve conflicts popover (new commit by an agent)",
    expectations: [
      "Popover anchored under the button, not clipped by the window edge",
      "Plan / Edit actions and the agent choice readable",
    ],
  });
  await page.mouse.click(1362, 171); // the popover's close button
  await expect(page.getByRole("button", { name: "Plan" })).toHaveCount(0);
});

test("changes: diff, inline comment add/edit, review bar", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Changes");
  await settle(page, 1500);
  await capture(page, {
    name: "05-changes-diff-top",
    title: "Changes tab: the diff list scrolled to the top",
    expectations: [
      "A gap between the first file card and the top of the diff section",
      "Diff code reads the same size as the 13px UI text beside it",
    ],
  });
  await page.mouse.click(326, 320); // client.ts under Committed
  await settle(page, 1500);
  await page.getByRole("switch", { name: "Show resolved comments" }).click();
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-diff",
    title: "Changes tab: a committed file's diff",
    expectations: [
      "File header: path, copy icon, Committed badge, Viewed checkbox, +/- counts",
      "Added lines green, line numbers aligned, syntax colours readable",
      "A resolved GitHub review thread is folded on its line",
    ],
  });
  await commentOnLine(page, 364, "Prefer a typed guard over typeof here", "05-changes-comment-input");
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-comment-added",
    title: "Inline comment added; review bar counts it",
    expectations: [
      "Comment card under line 6 with author and text",
      "Review bar reads '1 comment pending'",
    ],
  });
  // Clicking a comment's body edits it.
  await page.getByTestId(/^comment-/).first().click().catch(async () => {
    await page.mouse.click(800, 416);
  });
  await settle(page, 800);
  const edit = page.getByRole("button", { name: "Save" });
  if ((await edit.count()) > 0) {
    await capture(page, {
      name: "05-changes-comment-edit",
      title: "Editing an inline comment",
      expectations: ["Discard, Cancel and Save buttons; the text is editable in place"],
    });
    await page.getByRole("button", { name: "Cancel" }).first().click();
  }
  await page.mouse.click(571, 490); // unfold the resolved GitHub thread
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-github-thread",
    title: "Resolved GitHub review thread unfolded",
    expectations: [
      "Thread shows author, body and Resolved state; actions aligned",
      "hubot's reply renders markdown: bold, inline code, a bulleted list and a link",
      "':robot:' shows as the robot emoji",
      "octocat's comment and hubot's reply share one card, split by a rule",
    ],
  });

  await page.getByRole("button", { name: "Start review" }).click();
  await settle(page, 1000);
  await capture(page, {
    name: "05-changes-review-started",
    title: "After Start review",
    screen: true,
    expectations: [
      "A 'Review started on feat/empty-event-message' toast reads 'Comments will appear inline'",
      "The AI Review terminal pane is open at a readable height, its column active",
      "Pending comment count still shown",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 600);

  // Every workspace's terminals stay in the pane: another workspace's
  // review column dims while the one on screen stands out.
  await openWorkspace(page, "feat/alerting-logs");
  await settle(page, 1200);
  await capture(page, {
    name: "05-changes-review-other-workspace",
    title: "Switched workspace while a review runs",
    screen: true,
    expectations: [
      "The terminal pane still shows the AI Review column of feat/empty-event-message, dimmed",
      "Any feat/alerting-logs terminal is highlighted and scrolled into view",
    ],
  });
});

test("changes: search in diff", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Changes");
  await page.mouse.click(900, 500); // focus the diff
  await page.keyboard.press(`${mod}+f`);
  await settle(page, 600);
  await page.keyboard.type("event_message");
  await settle(page, 1000);
  await capture(page, {
    name: "05-changes-search",
    title: "Search in the diff (Ctrl+F)",
    expectations: [
      "Search bar with the query, match count and next/previous controls",
      "Matches highlighted in the diff; the current one distinct",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 500);
});

test("changes: commit box and its split menu", async ({ page }) => {
  await openWorkspace(page, "feat/alerting-logs");
  await openTab(page, "Changes");
  await capture(page, {
    name: "05-changes-uncommitted",
    title: "Changes tab with uncommitted edits",
    expectations: [
      "Uncommitted section lists alerting.ts (M) and levels.ts (A) with checkboxes",
      "Commit box under the Changes header, above its files; Commit disabled until a message is typed",
    ],
  });
  const message = page.getByRole("textbox", { name: "Message" });
  await message.fill("feat: add alert levels");
  await settle(page, 500);
  await capture(page, {
    name: "05-changes-commit-message",
    title: "Commit box with a message",
    expectations: ["Commit button enabled; message text not clipped"],
  });
  await message.press(`${mod}+a`);
  await settle(page, 300);
  await capture(page, {
    name: "05-changes-commit-message-selected",
    title: "Commit message with its text selected",
    expectations: ["The selected message text has a clearly visible blue highlight behind it"],
  });
  await page.getByRole("button", { name: "More commit options" }).click();
  await settle(page, 1000);
  await capture(page, {
    name: "05-changes-commit-split-menu",
    title: "Commit split-button menu",
    screen: true,
    rest: false,
    expectations: ["Commit variants (commit and push, amend, …) aligned, none clipped"],
  });
  await page.keyboard.press("Escape");
  await message.fill("");
});

test("changes: selected file row keeps its actions", async ({ page }) => {
  await openWorkspace(page, "feat/alerting-logs");
  await openTab(page, "Changes");
  await page.mouse.click(SELECTED_ROW.x, SELECTED_ROW.y); // alerting.ts under Uncommitted
  await page.mouse.move(900, 600); // off the row: no hover state
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-selected-row",
    title: "Selected file row without hover",
    expectations: [
      "Selected alerting.ts row shows status M, discard and + without hovering",
      "Status letter and action icons readable on the blue selection",
    ],
  });
});

test("changes: Escape closes the discard all confirmation", async ({ page }) => {
  await openWorkspace(page, "feat/alerting-logs");
  await openTab(page, "Changes");
  await page.getByRole("button", { name: "Discard all changes…", exact: true }).click();
  const confirm = page.getByRole("button", { name: "Discard all changes", exact: true });
  await expect(confirm).toBeVisible();
  await settle(page, 500);
  await capture(page, {
    name: "05-changes-discard-all-open",
    title: "Discard all changes? confirmation",
    expectations: ["Dialog centred over a dimmed window with Cancel and Discard all changes"],
  });
  await page.keyboard.press("Escape");
  await settle(page, 500);
  await capture(page, {
    name: "05-changes-discard-all-escaped",
    title: "After Escape on the confirmation",
    expectations: [
      "Dialog closed; the Changes tab shows again",
      "alerting.ts and levels.ts still listed under Uncommitted",
    ],
  });
  await expect(confirm).toHaveCount(0);
});

test("changes: generated files wait behind Load diff", async ({ page }) => {
  await openWorkspace(page, "feat/event-ingest");
  await openTab(page, "Changes");
  const load = page.getByRole("button", { name: "Load diff" });
  await expect(load).toHaveCount(2);
  await capture(page, {
    name: "05-changes-generated-deferred",
    title: "Generated files' diffs wait behind Load diff",
    expectations: [
      "package-lock.json and generated/schema.ts cards say the file is generated, with a Load diff button",
      "retry.ts and .gitattributes show their diffs as usual",
    ],
  });
  await load.first().click();
  await expect(load).toHaveCount(1);
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-generated-loaded",
    title: "A generated file's diff after Load diff",
    expectations: ["The clicked generated file's diff renders in place of the placeholder"],
  });
});

test("changes: filter menu picks what the lists show", async ({ page }) => {
  await openWorkspace(page, "feat/event-ingest");
  await openTab(page, "Changes");
  await expect(page.getByRole("button", { name: "Show committed changes" })).toHaveCount(0);
  await capture(page, {
    name: "05-changes-filter-row",
    title: "The list's filter row",
    expectations: [
      "The funnel button sits in its own right-aligned row above the lists",
      "The Committed header has a Hide checkbox, unchecked",
    ],
  });
  await page.getByRole("button", { name: "Filter changes" }).click();
  await settle(page, 1000);
  await capture(page, {
    name: "05-changes-filter-menu",
    title: "The list's filter menu",
    screen: true,
    rest: false,
    expectations: ["The menu lists only Generated files, checked"],
  });
  await page.keyboard.press("Escape");
  await settle(page, 500);
  // The Hide toggle is not observable: click its fixed point (1400x900 window).
  await page.mouse.click(463, 423);
  await settle(page, 500);
  await capture(page, {
    name: "05-changes-committed-hidden",
    title: "Committed group hidden",
    expectations: [
      "The Committed header shows a checked Hide checkbox and its count",
      "No committed file rows are listed under it",
    ],
  });
  await page.mouse.click(463, 423);
  await settle(page, 500);
});

test("changes: the Changes group holds the no changes placeholder", async ({ page }) => {
  await openWorkspace(page, "feat/keyvalues-cache");
  await openTab(page, "Changes");
  const placeholder = page.getByRole("status", { name: "No changes", exact: true });
  const changes = page.getByRole("button", { name: "Collapse Changes", exact: true });
  // The Hide toggle is not observable: click it on the Committed header's
  // row, at the sidebar's right edge (1400x900 window).
  const toggleHide = async () => {
    const header = await page.getByRole("button", { name: /^(Expand|Collapse) Committed$/ }).boundingBox();
    if (!header) throw new Error("no Committed header");
    await page.mouse.click(463, header.y + header.height / 2);
    await settle(page, 500);
  };
  await expect.soft(changes).toBeVisible();
  await expect(placeholder).toBeVisible();
  await capture(page, {
    name: "05-changes-no-changes-committed-shown",
    title: "Nothing uncommitted, Committed files shown",
    expectations: [
      "A Changes 0 header holds 'No changes' and its check icon",
      "Committed 2 follows, listing cache.ts and cache.test.ts, Hide unchecked",
      "No 'Nothing to commit' line and no commit box",
    ],
  });
  await page.getByRole("button", { name: "Collapse Committed", exact: true }).click();
  await settle(page, 500);
  await expect(placeholder).toBeVisible();
  await capture(page, {
    name: "05-changes-no-changes-committed-collapsed",
    title: "Nothing uncommitted, Committed collapsed",
    expectations: [
      "A Changes 0 header holds 'No changes' and its check icon",
      "The collapsed Committed header follows, Hide unchecked",
    ],
  });
  await page.getByRole("button", { name: "Expand Committed", exact: true }).click();
  await settle(page, 500);
  await toggleHide();
  await expect(placeholder).toBeVisible();
  await capture(page, {
    name: "05-changes-no-changes-committed-hidden",
    title: "Nothing uncommitted, Committed hidden",
    expectations: [
      "A Changes 0 header holds 'No changes' and its check icon",
      "Committed follows with Hide checked and no rows",
    ],
  });
  await toggleHide();
  await changes.click();
  await settle(page, 500);
  await expect(placeholder).toHaveCount(0);
  await capture(page, {
    name: "05-changes-no-changes-group-collapsed",
    title: "Nothing uncommitted, Changes collapsed",
    expectations: [
      "The collapsed Changes 0 header shows no placeholder under it",
      "Committed sits a group's gap below it, its files listed",
    ],
  });
  await page.getByRole("button", { name: "Expand Changes", exact: true }).click();
  await settle(page, 500);
});

test("changes: empty state wraps inside the file list", async ({ page }) => {
  await home(page);
  await page.keyboard.press(`${mod}+n`);
  await expect(page.getByRole("heading", { name: "New workspace" })).toBeVisible();
  await page.getByLabel("Workspaces", { exact: true }).fill("QA empty changes");
  await settle(page, 1200); // the line check is debounced
  await page.getByRole("button", { name: "Create workspace" }).click();
  await expect(page.getByRole("heading", { name: "New workspace" })).toHaveCount(0, {
    timeout: 30_000,
  });
  await settle(page, 1500);
  await openTab(page, "Changes");
  await expect(page.getByRole("status", { name: "No changes", exact: true })).toBeVisible();
  await capture(page, {
    name: "05-changes-empty",
    title: "Changes tab: a workspace with no changes",
    expectations: [
      "A Changes 0 header holds 'No changes' and its check icon",
      "The message wraps onto several lines inside the file list, clipped at neither edge",
    ],
  });
});

test("changes: a scrolled file's header stays pinned", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Changes");
  await settle(page, 1500);
  await page.mouse.move(900, 600);
  await page.mouse.wheel(0, 250);
  await settle(page, 800);
  await capture(page, {
    name: "05-changes-pinned-header",
    title: "Changes tab: a file's header pinned while its diff scrolls",
    expectations: [
      "The scrolled file's header (path, Viewed, +/- counts) sits at the top of the diff",
      "Diff lines pass under the header, not over it",
    ],
  });
});
