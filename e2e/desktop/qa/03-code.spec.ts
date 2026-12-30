// The Code tab of a stacked, conflicted workspace: the action row (Agent,
// the alerts button and its popover, Go to file), the stack panel, the file
// tree and the file view (code and Markdown preview), plus one non-default
// zoom.
//
// File tree rows are not observable elements, so those steps click a point
// found from an observable neighbour (the window is a fixed 1400x900 and the
// seed deterministic).
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, mod, openTab, openWorkspace, palette, settle, xPointer } from "./helpers.ts";

const BRANCH = "feat/empty-event-message";
const STACK_PARENT = "feat/event-ingest";

test.describe.configure({ mode: "serial" });

/** Leaves the file view (its "Back" row is not observable) for the overview. */
async function overview(page: Page) {
  const goToFile = page.getByRole("button", { name: "Go to file" });
  if ((await goToFile.count()) === 0) {
    await page.mouse.click(325, 123);
    await expect(goToFile).toBeVisible();
    await settle(page, 800);
  }
}

test("code: workspace Code tab, action row, alerts and Agent", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await settle(page, 2000);
  await expect(page.getByRole("textbox", { name: "Describe a task…" })).toHaveCount(0);
  await expect(page.getByRole("alert", { name: "1 file has conflicts" })).toHaveCount(0);
  await capture(page, {
    name: "03-code-workspace",
    title: "Code tab of a stacked workspace with a conflict",
    expectations: [
      "Header: branch → base picker, View PR, a checks pill reading 'N of M checks failing' (red), Merge… disabled",
      "Under the title card one row: Agent on the left; an alerts button (red icon and count) then Go to file on the right",
      "No inline prompt card and no alert banners; the stack panel follows the action row",
    ],
  });

  // The stack panel is not observable: crop its rail (fixed 1400x900 window).
  await capture(page, {
    name: "03-code-stack-rail",
    title: "Stack panel: rail alignment",
    clip: { x: 296, y: 270, width: 240, height: 150 },
    expectations: [
      "The vertical rail runs through the horizontal centre of every stack dot",
      "The rail ends at the base-branch arrow: the arrowhead is its tip, nothing runs below it",
    ],
  });

  // The fake gh puts the demo's stacked pull requests in GitHub stack #7.
  await expect(
    page.getByRole("button", { name: /^Stack level \d+ of \d+, GitHub stack #7$/ }),
  ).toBeVisible();
  await capture(page, {
    name: "03-code-stack-github",
    title: "Stack card: level button and pull request badges",
    expectations: [
      "The stack card's header ends in a GitHub-mark button reading the level from the bottom, as 'N/M'",
      "Each stack row with a pull request shows its number as a green badge (#412, #418)",
      "Each stack row ends in its diff count, then a ⋯ button, both centred in the row's height",
    ],
  });

  for (const branch of [STACK_PARENT, BRANCH]) {
    await expect(page.getByRole("status", { name: `Branch ${branch}` })).toBeVisible();
  }
  await capture(page, {
    name: "03-code-stack-branches",
    title: "Stack card: each row names its branch",
    expectations: [
      `Each stack row shows its branch (${STACK_PARENT}, ${BRANCH}) in muted mono text on the line under its title`,
      "The row's second line reads: pull request badge, the branch, then the relative time",
      "A long branch truncates with an ellipsis instead of pushing the diff count or ⋯ out of the row",
    ],
  });

  await page.getByRole("button", { name: /^Stack level \d+ of \d+, GitHub stack #7$/ }).click();
  await expect(page.getByRole("menuitem", { name: "Unstack on GitHub" })).toBeVisible();
  await settle(page, 400);
  await capture(page, {
    name: "03-code-stack-menu",
    title: "Stack card: the GitHub stack menu",
    expectations: [
      "A menu under the level button: Open on GitHub, Unstack on GitHub and Merge stack…",
      "One line per item, with no descriptions, in the plain menu style",
      "The menu is fully inside the stack card's column and draws over the rows",
    ],
  });

  // Merging and reordering a GitHub stack ask first; cancel both.
  const cancel = page.getByTestId("confirm-cancel");
  await page.getByRole("menuitem", { name: "Merge stack…" }).click();
  await expect(page.getByRole("dialog", { name: "Merge stack #7?", exact: true })).toBeVisible();
  await expect(page.getByTestId("confirm-confirm")).toHaveAccessibleName("Merge stack");
  await settle(page, 600);
  await capture(page, {
    name: "03-code-stack-merge-confirm",
    title: "Stack card: Merge stack asks first",
    expectations: [
      "The title asks 'Merge stack #7?' and the message says every pull request merges at once",
      "Cancel and a 'Merge stack' button, bottom right",
    ],
  });
  await cancel.click();
  await expect(cancel).toHaveCount(0);

  // Each row's ⋯ menu moves that row's workspace: here the bottom one.
  await page.getByRole("button", { name: "More actions for feat/event-ingest" }).click();
  await expect(page.getByRole("menuitem", { name: "Open pull request" })).toBeVisible();
  await settle(page, 400);
  await capture(page, {
    name: "03-code-stack-row-menu",
    title: "Stack card: a row's ⋯ menu",
    expectations: [
      "A menu under the bottom row's ⋯ button: Open pull request, a line, Move up, Move down (greyed, the bottom), Take out of stack",
      "One line per item, with no descriptions, in the plain menu style",
    ],
  });
  await page.getByRole("menuitem", { name: "Move up" }).click();
  const reorder = page.getByRole("dialog", { name: "Reorder stack #7 on GitHub too?", exact: true });
  await expect(reorder).toBeVisible();
  await expect(page.getByTestId("confirm-confirm")).toHaveAccessibleName("Reorder");
  await settle(page, 600);
  await capture(page, {
    name: "03-code-stack-reorder-confirm",
    title: "Stack card: reordering a GitHub stack asks first",
    expectations: [
      "The title asks 'Reorder stack #7 on GitHub too?' and the message says the pull requests are stacked again",
      "Cancel and a 'Reorder' button, bottom right",
    ],
  });
  await cancel.click();
  await expect(reorder).toHaveCount(0);
  await page.mouse.click(1200, 1000);
  await settle(page, 400);

  const alerts = page.getByRole("button", { name: /^Alerts/ });
  await alerts.click();
  const conflicts = page.getByRole("alert", { name: "1 file has conflicts" });
  await expect(conflicts).toBeVisible();
  await settle(page, 600);
  await capture(page, {
    name: "03-code-alerts-popover",
    title: "Code tab: the alerts popover",
    expectations: [
      "A popover under the alerts button lists each alert as its own card",
      "The red '1 file has conflicts' alert keeps its Resolve… action",
    ],
  });
  await page.keyboard.press("Escape");
  await expect(conflicts).toHaveCount(0);

  await page.getByRole("button", { name: "Start an agent", exact: true }).click();
  const title = (p: Page) => p.getByRole("dialog", { name: "Start a new agent session" });
  await expect(title(page)).toBeVisible();
  const dialog = page;
  await expect(dialog.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "More submit options" })).toHaveCount(0);
  await settle(page, 800);
  await capture(page, {
    name: "03-code-agent-prompt",
    title: "Agent opens the agent prompt",
    screen: true,
    rest: false,
    expectations: [
      "The Start a new agent session dialog is open on this workspace",
      "Its footer ends in a Send icon button, with no Edit/Plan split menu",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 600);

  // The stack panel's help icon, right of its "Stack" title (not
  // observable; its place below the action row).
  await page.mouse.move(383, 367, { steps: 4 });
  await settle(page, 1500);
  await capture(page, {
    name: "03-code-stack-help-tooltip",
    title: "Stack panel help tooltip",
    screen: true,
    rest: false,
    expectations: ["Tooltip explains stacks and is fully on screen"],
  });

  // The file tree: scroll to it. A workspace's Code tab draws no README.
  await page.mouse.move(800, 700);
  await page.mouse.wheel(0, 600);
  await settle(page, 800);
  await capture(page, {
    name: "03-code-tree-and-readme",
    title: "Code tab scrolled: file tree, no README preview",
    expectations: [
      "Tree rows (packages, .gitignore, README.md) aligned; names in the neutral text colour, packages has a changed dot after its name",
      "No README card or 'No README.md' box under the tree on a workspace",
    ],
  });
});

test("code: file view, Markdown preview and a TSX file", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  // Open README.md from the picker: the tree rows are not observable.
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  // Markdown opens in its preview.
  await expect(page.getByRole("tab", { name: "Preview", selected: true })).toBeVisible();
  await capture(page, {
    name: "03-code-file-view-preview",
    title: "File view: README.md opens in its Markdown preview",
    expectations: [
      "Tree on the left (packages expanded to api/web), README.md highlighted",
      "Rendered Markdown (headings, no line numbers); Preview selected in the Code/Preview toggle",
    ],
  });

  // Cmd+F searches the rendered preview: "ingest" shows twice in it.
  await page.keyboard.press(`${mod}+f`);
  const find = page.getByRole("textbox", { name: "Find" });
  await expect(find).toBeVisible();
  await page.keyboard.type("ingest");
  await settle(page, 600);
  await capture(page, {
    name: "03-code-file-view-preview-find",
    title: "File view: find in the Markdown preview",
    expectations: [
      "Find bar top right of the preview reads '1 of 2'",
      "Both 'ingest' words in the rendered text are highlighted, the first stronger",
    ],
  });
  await page.keyboard.press("Enter");
  await settle(page, 400);
  await capture(page, {
    name: "03-code-file-view-preview-find-next",
    title: "File view: next match in the Markdown preview",
    expectations: [
      "Find bar reads '2 of 2'",
      "The 'ingest' in the Packages list is now the stronger highlight",
    ],
  });
  await page.keyboard.press("Escape");
  await expect(find).toHaveCount(0);

  // A click on a block comments on its source lines.
  await page.getByRole("button", { name: "Block 2", exact: true }).click();
  await page.getByRole("textbox", { name: "Add a comment…" }).click();
  await page.keyboard.type("Name the alerting service");
  await settle(page, 300);
  await capture(page, {
    name: "03-code-file-view-preview-draft",
    title: "Preview: writing a comment on a block",
    expectations: [
      "The paragraph under the title is tinted as selected",
      "The comment box sits under that paragraph, the blocks below it pushed down",
    ],
  });
  await page.getByRole("button", { name: "Add comment" }).click();
  await settle(page, 600);
  await expect(page.getByRole("status", { name: "1 comment pending" })).toBeVisible();
  await capture(page, {
    name: "03-code-file-view-preview-comment",
    title: "Preview: a comment on a block",
    expectations: [
      "The paragraph is tinted as commented, its comment card under it",
      "The header shows '1 comment pending'",
    ],
  });
  await page.getByTestId("markdown-code").click();
  await settle(page, 1000);
  await capture(page, {
    name: "03-code-file-view-markdown",
    title: "File view: README.md as code",
    expectations: [
      "Line numbers, Markdown highlighting, 'Modified … ago', Code selected in the toggle",
      "The preview's comment shows under the paragraph's last line, those lines tinted",
    ],
  });

  await page.keyboard.press(`${mod}+p`);
  await expect(search).toBeVisible();
  await search.fill("Home.tsx");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  await capture(page, {
    name: "03-code-file-view-tsx",
    title: "File view: a conflicted TSX file",
    expectations: [
      "TSX syntax colours readable in this theme",
      "Conflict markers or conflict state shown for Home.tsx",
      "Tree expanded to packages/web/src/pages with Home.tsx selected",
    ],
  });

  // A copy button turns into a green check, then back.
  await page.getByRole("button", { name: "Copy file path" }).click();
  await settle(page, 400);
  await capture(page, {
    name: "03-code-file-view-path-copied",
    title: "File view: file path copied",
    expectations: ["The Copy file path button beside the path shows a green check"],
  });
  await settle(page, 2500);
  await capture(page, {
    name: "03-code-file-view-path-copy-reverted",
    title: "File view: copy button reverted",
    expectations: ["The Copy file path button shows the copy icon again"],
  });
});

test("code: zoom 120%", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await page.keyboard.press(`${mod}+=`);
  await page.keyboard.press(`${mod}+=`);
  await settle(page, 1500);
  try {
    await capture(page, {
      name: "03-code-workspace-zoom-in",
      title: "Code tab at a larger UI zoom (Ctrl+= twice)",
      expectations: [
        "Everything scales together: sidebar, header, tabs, text",
        "Nothing clips or overlaps at the larger size",
      ],
    });
  } finally {
    await page.keyboard.press(`${mod}+-`);
    await page.keyboard.press(`${mod}+-`);
    await settle(page, 1000);
  }
});

// The home Code tab's Commits column. Its rows are not observable; the
// first one sits under the "Today" label at the column's top.
test("code: commit history hover", async ({ page }) => {
  await home(page);
  await openTab(page, "Code");
  await settle(page, 1500);
  for (const [name, y, expectations] of [
    ["03-code-history-hover-first", 210, [
      "Hovered first commit: one even card, no shadow showing through its fill",
      "Card fill matches the row highlight behind the dot (no darker inner card)",
    ]],
    ["03-code-history-hover-other", 295, [
      "Hovered second commit: row highlight behind dot and text, same tone throughout",
    ]],
  ] as const) {
    await page.mouse.move(1288, y);
    xPointer(1288, y);
    await settle(page, 500);
    await capture(page, { name, title: "Code tab commit history: hovered row", rest: false, expectations: [...expectations] });
  }
});

test("code: workspace title in the header, edited inline", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await settle(page, 1500);
  const edit = page.getByRole("button", { name: "Edit workspace title" });
  await expect(edit).toBeVisible();
  await capture(page, {
    name: "03-code-title",
    title: "Header: workspace title with its edit pencil",
    expectations: [
      "The header shows the workspace title where the branch name was, with a small pencil after it",
      "The stack card's first row holds the branch, an arrow, the target picker and an outlined Stack on this… button",
      "The Code tab has no separate title heading above the description",
    ],
  });

  await edit.hover();
  await settle(page, 1500);
  await capture(page, {
    name: "03-code-title-edit-tooltip",
    title: "Header: hovering the title's edit pencil",
    screen: true,
    rest: false,
    expectations: [
      "A tooltip reading \"Edit title\" shows just below the pencil",
      "The pencil shows its ghost hover background",
    ],
  });

  await edit.click();
  const input = page.getByRole("textbox", { name: "Workspace title" });
  await expect(input).toBeVisible();
  await capture(page, {
    name: "03-code-title-editing",
    title: "Header: editing the workspace title",
    expectations: [
      "The header title becomes a focused one-line editor holding the current title",
      "Cancel and Save buttons sit right after the editor, in the header row",
    ],
  });
  await page.keyboard.press("Escape");
  await expect(input).toHaveCount(0);
  await home(page);
});

test("code: part of the header title selects and copies", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await settle(page, 1500);
  const edit = page.getByRole("button", { name: "Edit workspace title" });
  await edit.click();
  const input = page.getByRole("textbox", { name: "Workspace title" });
  const title = await input.inputValue();
  await page.keyboard.press("Escape");
  await expect(input).toHaveCount(0);

  // From just left of the pencil, leftwards over the title's tail.
  const pencil = await edit.boundingBox();
  if (!pencil) throw new Error("no pencil");
  const y = pencil.y + pencil.height / 2;
  await page.mouse.move(pencil.x - 6, y);
  await page.mouse.down();
  for (let dx = 20; dx <= 80; dx += 20) await page.mouse.move(pencil.x - 6 - dx, y);
  await page.mouse.up();
  await settle(page, 300);
  await capture(page, {
    name: "03-code-title-selected",
    title: "Header: the title's tail selected by a drag",
    expectations: [
      "The last few characters of the header title have a selection highlight; the rest of it does not",
      "The title is not in edit mode: no text box, Cancel or Save",
    ],
  });

  await page.keyboard.press(`${mod}+c`);
  await palette(page);
  await page.keyboard.press(`${mod}+v`);
  const search = page.getByRole("textbox", { name: "Type a command or search…" });
  const pasted = await search.inputValue();
  await capture(page, {
    name: "03-code-title-pasted",
    title: "The copied part pasted into the palette",
    expectations: ["The palette's search box holds only the selected tail of the workspace title"],
  });
  expect(pasted.length).toBeGreaterThan(0);
  expect(pasted.length).toBeLessThan(title.length);
  expect(title.endsWith(pasted)).toBe(true);
  await page.keyboard.press("Escape");
  await home(page);
});

test("code: two columns, files on the right, capped width", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await settle(page, 1200);
  await capture(page, {
    name: "03-code-two-columns",
    title: "Code tab at 1400px: description column and files column",
    expectations: [
      "Left, wider column: title card, the Agent / Go to file row, then the stack panel",
      "Right, thinner column: the file list, its top level with the description card's",
      "The Commits column stays on the far right",
    ],
  });
  await page.setViewportSize({ width: 2400, height: 900 });
  await settle(page, 1200);
  await capture(page, {
    name: "03-code-max-width",
    title: "Code tab at 2400px: content stops at its max width",
    expectations: [
      "The two columns stop growing and sit centred, with empty space either side",
      "The file list stays right of the description column",
    ],
  });
  await page.setViewportSize({ width: 1400, height: 900 });
});

test("code: Go to file shrinks in a narrow window", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await page.setViewportSize({ width: 1000, height: 900 });
  await settle(page, 1200);
  const goToFile = page.getByRole("button", { name: "Go to file" });
  await expect(goToFile).toBeVisible();
  await capture(page, {
    name: "03-code-go-to-file-narrow",
    title: "Code tab at 1000px: Go to file shrinks",
    expectations: [
      "Go to file is narrower than 280px but its icon, label and shortcut are not clipped by the right panel",
      "Start an agent keeps its full label on the left",
      "The file list wraps below the stack panel in one column",
    ],
  });
  await page.setViewportSize({ width: 1400, height: 900 });
});

test("code: the Commits column's edge drags its width", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await overview(page);
  await settle(page, 1500);
  // The handle is not observable: the column starts 240px from the right
  // edge of the fixed 1400x900 window.
  const y = 500;
  const drag = async (from: number, to: number) => {
    await page.mouse.move(from, y);
    await page.mouse.down();
    await page.mouse.move(to, y, { steps: 6 });
    await page.mouse.up();
    await settle(page, 400);
  };
  await page.mouse.move(1161, y);
  await settle(page, 300);
  await capture(page, {
    name: "03-code-history-default",
    title: "Commits column at its default width, edge hovered",
    expectations: [
      "The Commits column on the right is about 240px wide",
      "A thin highlight runs down the column's left edge under the pointer",
    ],
  });

  await drag(1161, 1400 - 420);
  await capture(page, {
    name: "03-code-history-wide",
    title: "Commits column dragged to 420px",
    expectations: [
      "The Commits column is about 420px wide; commit titles show more text",
      "The overview on the left shrinks to fit; nothing overlaps or clips",
    ],
  });

  await drag(1400 - 419, 1390);
  await capture(page, {
    name: "03-code-history-min",
    title: "Commits column dragged past its minimum",
    expectations: [
      "The Commits column stops at about 220px wide, its timeline still drawn",
    ],
  });

  await page.mouse.dblclick(1400 - 219, y);
  await settle(page, 400);
  await page.mouse.move(700, y);
  await capture(page, {
    name: "03-code-history-reset",
    title: "Double-clicking the edge resets the width",
    expectations: ["The Commits column is back to about 240px wide"],
  });
});
