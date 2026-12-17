// Reviewed hunks (the "Move-aware diff" preview): Mark reviewed folds a
// hunk to one row that stays folded across reloads, and a hunk whose lines
// changed after it was marked reopens with "Changed since review".
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { appBinary } from "../env.ts";
import { appEnv } from "../harness.ts";
import { CACHE, writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const FILE = "packages/api/src/quota.ts";

const filler = (from: number) =>
  Array.from(
    { length: 8 },
    (_, i) => `export const LIMIT_${from + i} = ${(from + i) * 10};`,
  ).join("\n");

const quota = (
  perMinute: string,
  burst: string,
) => `export function perMinute(plan: string): number {
  return ${perMinute};
}

${filler(1)}

export function burst(plan: string): number {
  return ${burst};
}
`;

function commit(message: string): void {
  const f = fixture();
  execFileSync(appBinary, ["commit", CACHE, "-m", message], {
    cwd: f.repo,
    env: {
      ...appEnv({ ...f, bin: join(f.root, "bin") }),
      TREQ_APP_DATA_DIR: join(f.home, ".local/share/com.treq"),
    },
    stdio: "pipe",
  });
}

const write = (text: string) =>
  writeInWorkspace(fixture().repo, CACHE, FILE, text);

async function workingCopyOnly(page: Page): Promise<void> {
  const hide = page.getByRole("checkbox", { name: "Hide", checked: false });
  if ((await hide.count()) > 0) await hide.click();
}

const mark = (n: number) => `Mark reviewed: ${FILE} change ${n}`;

test("reviewed hunks: mark, fold and reopen", async ({ page }) => {
  write(quota("60", "10"));
  commit("feat: plan quotas");
  write(quota('plan === "pro" ? 600 : 60', 'plan === "pro" ? 100 : 10'));
  await ready(page);
  for (let i = 0; i < 4; i += 1) await page.keyboard.press(`${mod}+-`);
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await page.getByRole("button", { name: FILE, exact: true }).click();
  await settle(page, 1500);
  await expect(page.getByRole("button", { name: mark(1) })).toBeVisible();
  await expect(page.getByRole("button", { name: mark(2) })).toBeVisible();
  await capture(page, {
    name: "22-reviewed-01-pending",
    title: "Each hunk offers Mark reviewed",
    expectations: [
      "quota.ts shows two hunks, each with a 'Mark reviewed' button at the right of its @@ header",
      "Both hunks show their red and green lines",
    ],
  });

  await page.getByRole("button", { name: mark(1) }).click();
  await settle(page, 800);
  await expect(
    page.getByRole("group", { name: `Reviewed: ${FILE} change 1, 2 lines` }),
  ).toBeVisible();
  await capture(page, {
    name: "22-reviewed-02-folded",
    title: "A reviewed hunk folds to one row",
    expectations: [
      "The first hunk is one muted row: a green check, 'Reviewed · 2 lines' and 'Undo review' at the right",
      "The second hunk still shows its lines and its 'Mark reviewed' button",
    ],
  });

  await page.getByRole("button", { name: mark(2) }).click();
  await settle(page, 800);
  // The agent rewrites the second change after it was reviewed.
  write(quota('plan === "pro" ? 600 : 60', 'plan === "pro" ? 120 : 10'));
  await settle(page, 2500);
  await expect(
    page.getByRole("status", {
      name: `Changed since review: ${FILE} change 2`,
    }),
  ).toBeVisible();
  await capture(page, {
    name: "22-reviewed-03-changed-since-review",
    title: "An edited hunk reopens; the other stays reviewed",
    expectations: [
      "The first hunk is still the folded 'Reviewed · 2 lines' row",
      "The second hunk shows its lines again, with a 'Changed since review' badge beside 'Mark reviewed'",
    ],
  });

  await page
    .getByRole("button", { name: `Undo review: ${FILE} change 1` })
    .click();
  await settle(page, 800);
  await expect(page.getByRole("button", { name: mark(1) })).toBeVisible();
});
