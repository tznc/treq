// A PR body in Dependabot's form: raw HTML `<details>` sections, and list
// items with inline `<code>` and links inside a blockquote. Each section
// starts closed with its summary showing, opens on a click, and its list
// items show their own text.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { focusMain, settle } from "./helpers.ts";

const overrides = () => join(fixture().home, "fake-gh-prs.json");
const PRS_TAB = { x: 422, y: 62 };
const FIRST_ROW = { x: 700, y: 147 };

const BODY = `Bumps [tailwindcss](https://github.com/tailwindlabs/tailwindcss) from 3.4.19 to 4.3.5.
<details>
<summary>Release notes</summary>
<p><em>Sourced from <a href="https://github.com/tailwindlabs/tailwindcss/releases">tailwindcss's releases</a>.</em></p>
<blockquote>
<h2>v4.3.5</h2>
<h3>Fixed</h3>
<ul>
<li>Canonicalization: improve performance with many functional variant values (e.g. a <code>matchVariant</code> plugin) (<a href="https://github.com/tailwindlabs/tailwindcss/pull/20663">#20663</a>)</li>
<li>Don't crash for a <code>color-mix(…)</code> without a color interpolation method (<a href="https://github.com/tailwindlabs/tailwindcss/pull/20658">#20658</a>)</li>
<li>Ensure <code>@tailwindcss/oxide-wasm32-wasi</code> loads instead of hanging forever (<a href="https://github.com/tailwindlabs/tailwindcss/pull/20667">#20667</a>)</li>
</ul>
</blockquote>
</details>
<details>
<summary>Commits</summary>
<ul>
<li><a href="https://github.com/tailwindlabs/tailwindcss/commit/0e3b1a4"><code>0e3b1a4</code></a> 4.3.5 (<a href="https://github.com/tailwindlabs/tailwindcss/pull/20670">#20670</a>)</li>
</ul>
</details>
<br />

Dependabot will resolve any conflicts with this PR as long as you don't alter it yourself.`;

test.describe.configure({ mode: "serial" });
test.afterAll(() => rmSync(overrides(), { force: true }));

test("github-details: Dependabot's collapsible release notes", async ({ page }) => {
  test.setTimeout(180_000);
  writeFileSync(
    overrides(),
    JSON.stringify({
      "docs/ingest-runbook": { title: "chore(deps-dev): Bump tailwindcss from 3.4.19 to 4.3.5", body: BODY },
    }),
  );
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  const github = page.getByRole("button", { name: "GitHub", exact: true });
  await expect(github).toBeVisible({ timeout: 60_000 });
  await github.click();
  await settle(page, 2000);
  await page.mouse.click(PRS_TAB.x, PRS_TAB.y);
  await settle(page, 2000);
  await page.getByRole("textbox", { name: "Search PRs" }).fill("tailwindcss");
  await settle(page, 1500);
  await page.mouse.click(FIRST_ROW.x, FIRST_ROW.y);
  await expect(page.getByRole("button", { name: "Review changes" })).toBeVisible();
  await settle(page, 2000);

  const notes = page.getByRole("button", { name: "Release notes" });
  await expect(notes).toBeVisible();
  await expect(page.getByRole("button", { name: "Commits" })).toBeVisible();
  await capture(page, {
    name: "32-github-details-01-closed",
    title: "Dependabot PR body: sections closed",
    expectations: [
      "'Release notes' and 'Commits' each show as one row with a ▸ triangle; their content is hidden",
      "The text before and after the sections renders as paragraphs",
    ],
  });

  await notes.click();
  await settle(page, 1000);
  await capture(page, {
    name: "32-github-details-02-open",
    title: "Dependabot PR body: release notes open",
    expectations: [
      "'Release notes' shows ▾ and its quoted v4.3.5 notes below it; 'Commits' stays closed",
      "Each Fixed bullet shows its full sentence, with inline code chips and #links, not empty grey bars",
    ],
  });

  await notes.click();
  await settle(page, 1000);
  await capture(page, {
    name: "32-github-details-03-closed-again",
    title: "Dependabot PR body: release notes closed again",
    expectations: ["The release notes are hidden again behind the ▸ row"],
  });
});
