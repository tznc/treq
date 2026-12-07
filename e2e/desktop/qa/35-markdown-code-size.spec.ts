// Markdown type: the body reads at the UI's body size, inline and block code
// at its code size, tables at the body size, and all of it follows the zoom.
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, settle } from "./helpers.ts";

const BRANCH = "feat/empty-event-message";
const FILE = "docs/adding-guides.md";
const DOC = `# Adding guides

Adding a new guide requires:

- YAML frontmatter
- A navigation entry in a separate file

Frontmatter looks like this. \`title\` and \`description\` are required.

\`\`\`yaml
---
title: How to connect
description: Connect to your database from a frontend app
---
\`\`\`

## Profiles

| Profile | Services |
| --- | --- |
| \`billing\` | \`stripe-cli\`, \`stripe-sync\` |
| \`ngrok\` | \`ngrok\`, \`ngrok-proxy\` |

The navigation is defined in \`NavigationMenu.constants.ts\`.
`;

test("markdown: text follows the UI type scale and zoom", async ({ page }) => {
  writeInWorkspace(fixture().repo, BRANCH, FILE, DOC);
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("adding-guides");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  // The Code/Preview toggle is not always observable: click its point.
  const preview = page.getByRole("button", { name: "Preview" });
  if ((await preview.count()) > 0) {
    await preview.click();
  } else {
    await page.mouse.click(1310, 164);
  }
  await settle(page, 1000);
  const expectations = [
    "Paragraph and table text match the UI's body text (file tree names, path bar)",
    "Inline code, table code and code block text read at one mono size, a step below the body",
    "Headings step up from the body in proportion",
  ];
  await capture(page, {
    name: "35-markdown-code-size-preview",
    title: "Markdown preview at 100% zoom",
    expectations,
  });
  try {
    for (let i = 0; i < 10; i++) await page.keyboard.press(`${mod}+=`);
    await settle(page, 1500);
    await capture(page, {
      name: "35-markdown-code-size-preview-150",
      title: "Markdown preview at 150% zoom",
      expectations: ["Every markdown size scales with the UI at 150%", ...expectations.slice(1)],
    });
  } finally {
    for (let i = 0; i < 10; i++) await page.keyboard.press(`${mod}+-`);
    await settle(page, 500);
  }
});
