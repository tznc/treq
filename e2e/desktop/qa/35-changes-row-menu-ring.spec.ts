// Right-clicking a Changes row opens its menu without focusing the row, so
// no keyboard focus ring is drawn around it.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture, git } from "../fixture.ts";
import { appEnv } from "../harness.ts";
import { writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

const BRANCH = "feat/row-menu-ring";
const FILES = ["lib/backends.ex", "lib/users.ex", "lib/source.ex"];

test("changes row menu: a right-clicked row draws no focus ring", async ({ page }) => {
  const f = fixture();
  const treq = (...args: string[]) =>
    execFileSync(appBinary, args, {
      cwd: f.repo,
      env: {
        ...appEnv({ ...f, bin: join(f.root, "bin") }),
        TREQ_APP_DATA_DIR: join(f.home, ".local/share/com.treq"),
      },
      stdio: "pipe",
    });
  for (const file of FILES) {
    const path = join(f.repo, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, `# ${file}\n`);
  }
  git("add", ...FILES);
  git("commit", "-m", "chore: base files");
  treq("add", BRANCH);
  for (const file of FILES) writeInWorkspace(f.repo, BRANCH, file, `# ${file}\n\nwip\n`);

  await openWorkspace(page, BRANCH);
  await openTab(page, "Changes");
  await settle(page, 1500);
  const row = page.getByRole("button", { name: "lib/source.ex", exact: true });
  await expect(row).toBeVisible();
  const at = (await row.boundingBox())!;
  await page.mouse.click(at.x + 60, at.y + at.height / 2, { button: "right" });
  await settle(page, 1000);
  await capture(page, {
    name: "35-changes-row-menu-ring-01-menu",
    title: "Row menu open on source.ex",
    screen: true,
    rest: false,
    expectations: [
      "The row menu is open beside source.ex",
      "source.ex has no blue focus ring around it",
    ],
  });
});
