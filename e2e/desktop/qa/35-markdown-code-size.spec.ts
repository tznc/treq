// Markdown preview type: a fenced code block reads at the prose's scale
// (smaller than the paragraph text), not at a fixed mono size that outgrew it.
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
hideToc: true
---
\`\`\`

The navigation is defined in \`NavigationMenu.constants.ts\`.
`;

test("markdown: code block text follows the prose size", async ({ page }) => {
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
  await capture(page, {
    name: "35-markdown-code-size-preview",
    title: "Markdown preview: paragraph, inline code and a code block",
    expectations: [
      "Code block text is slightly smaller than the paragraph text, not larger",
      "Inline code and code block text read at one size",
    ],
  });
});
