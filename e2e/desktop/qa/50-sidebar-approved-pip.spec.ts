// An open PR's review decision hangs a pip off the bottom-right corner of
// its workspace's branch icon: green when approved, red when changes are
// requested. Pending, merged and closed PRs get none.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, ready, row, settle } from "./helpers.ts";

const overrides = () => join(fixture().home, "fake-gh-prs.json");

test.describe.configure({ mode: "serial" });
test.afterAll(() => rmSync(overrides(), { force: true }));

test("sidebar-approved-pip: approved and changes-requested PRs carry a pip", async ({ page }) => {
  test.setTimeout(180_000);
  writeFileSync(
    overrides(),
    JSON.stringify({
      "feat/event-ingest": { reviewDecision: "APPROVED" },
      "feat/keyvalues-cache": { reviewDecision: "CHANGES_REQUESTED" },
      "feat/empty-event-message": { reviewDecision: "REVIEW_REQUIRED" },
    }),
  );
  await ready(page);
  await home(page);
  // The PR poller rereads GitHub every 60s.
  await settle(page, 65_000);
  const box = await row(page, "feat/event-ingest").first().boundingBox();
  if (!box) throw new Error("row not drawn");
  await capture(page, {
    name: "50-sidebar-approved-pip",
    title: "Approved and changes-requested rows next to pending ones",
    clip: { x: 0, y: Math.max(0, box.y - 120), width: box.x + box.width + 8, height: 280 },
    expectations: [
      "feat/event-ingest's branch icon has a green pip, feat/keyvalues-cache's a red pip",
      "Each pip hangs off the icon's bottom-right corner without covering the icon's strokes",
      "No other row's branch icon has a pip",
    ],
  });
});
