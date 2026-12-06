// The Changes tab's row menu marks every selected file viewed at once.
//
// Menus are popup windows Playwright can't reach, so the item is picked
// with a real X click at its offset from the pointer the menu opened at.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture, git } from "../fixture.ts";
import { appEnv } from "../harness.ts";
import { writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle, xPointer } from "./helpers.ts";

const BRANCH = "feat/bulk-viewed";
const FILES = ["lib/backends.ex", "lib/users.ex", "lib/source.ex"];
/** "Mark 3 files as viewed", below the pointer the menu opened at. */
const MARK = { dx: 60, dy: 131 };

test("changes bulk viewed: the row menu marks the selection viewed", async ({ page }) => {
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
  treq("add", BRANCH, "--exact-branch");
  for (const file of FILES) writeInWorkspace(f.repo, BRANCH, file, `# ${file}\n\nwip\n`);

  await openWorkspace(page, BRANCH);
  await openTab(page, "Changes");
  await settle(page, 1500);
  const row = (file: string) => page.getByRole("button", { name: file, exact: true });
  await expect(row("lib/backends.ex")).toBeVisible();
  await row("lib/backends.ex").click();
  await row("lib/users.ex").click({ modifiers: ["Shift"] });
  await settle(page, 500);
  const at = (await row("lib/source.ex").boundingBox())!;
  const point = { x: at.x + 60, y: at.y + at.height / 2 };
  await page.mouse.click(point.x, point.y, { button: "right" });
  await settle(page, 1000);
  await capture(page, {
    name: "34-changes-bulk-viewed-01-menu",
    title: "Row menu with three files selected",
    screen: true,
    rest: false,
    expectations: [
      "The menu lists Copy relative path, Copy full path and Open in…",
      "Below a separator, a check-icon item reads 'Mark 3 files as viewed'",
    ],
  });
  await xPointer(page, point.x + MARK.dx, point.y + MARK.dy, 1);
  await page.mouse.move(900, 700);
  await settle(page, 1200);
  await capture(page, {
    name: "34-changes-bulk-viewed-02-marked",
    title: "Three files marked viewed",
    expectations: [
      "Every file card's Viewed toggle is checked and its diff is collapsed",
      "The three file rows stay selected",
    ],
  });
  await expect(page.getByRole("checkbox", { name: "Viewed lib/users.ex" })).toBeChecked();
  await expect(page.getByRole("checkbox", { name: "Viewed lib/source.ex" })).toBeChecked();
  await expect(page.getByRole("checkbox", { name: "Viewed lib/backends.ex" })).toBeChecked();
});
