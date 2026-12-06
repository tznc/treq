// A folder moved without edits lists each file once in the Changes tab, as
// `old -> new` with a Moved label, instead of a Deleted card and an added
// one. Moves the alerting workspace's packages/web on disk, then back.
import { readdirSync, readFileSync, renameSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { workspaceDir } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

const ALERTING = "feat/alerting-logs";

/** The checkout of the running QA app's alerting workspace. */
function alertingDir(): string {
  const roots = readdirSync(tmpdir())
    .filter((d) => d.startsWith("treq-qa-"))
    .map((d) => join(tmpdir(), d))
    .filter((d) => statSync(join(d, "qa-extra.json"), { throwIfNoEntry: false })?.isFile() ?? false)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  const root = roots[0];
  if (!root) throw new Error("no QA fixture");
  const { repo } = JSON.parse(readFileSync(join(root, "qa-extra.json"), "utf8"));
  return workspaceDir(repo, ALERTING);
}

test("changes moved: an unedited folder move lists as Moved", async ({ page }) => {
  const dir = alertingDir();
  const from = join(dir, "packages", "web");
  const to = join(dir, "packages", "web-app");
  await openWorkspace(page, ALERTING);
  renameSync(from, to);
  try {
    await openTab(page, "Changes");
    await settle(page, 2500);
    const moved = page.getByRole("heading", {
      name: "packages/web/src/pages/Home.tsx -> packages/web-app/src/pages/Home.tsx",
    });
    await expect(moved).toBeVisible();
    await capture(page, {
      name: "23-changes-moved-01-folder",
      title: "packages/web moved to packages/web-app without edits",
      expectations: [
        "Each moved file has one card ending in its whole new path `-> …/web-app/...`; a long old path is cut from its start (`…`), never the new one",
        "Those cards carry a blue Moved label right after the copy button, and no Deleted label or +/- counts",
        "alerting.ts still shows its edited diff as before",
      ],
    });
    const long = page.getByRole("heading", {
      name: "packages/web/src/components/EventFeed.tsx -> packages/web-app/src/components/EventFeed.tsx",
    });
    await long.hover();
    await settle(page, 1500);
    await capture(page, {
      name: "23-changes-moved-02-full-path-tooltip",
      title: "Hovering a cut-short path shows it whole",
      screen: true,
      rest: false,
      expectations: [
        "A tooltip over the EventFeed.tsx card reads the full `packages/web/src/components/EventFeed.tsx -> packages/web-app/src/components/EventFeed.tsx`",
      ],
    });
  } finally {
    renameSync(to, from);
  }
});
