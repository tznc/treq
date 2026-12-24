// A reply an agent drafts with `treq agent-review reply` fills the reply box
// under its GitHub thread, and posts only when the user sends it.
import { execFileSync } from "node:child_process";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

const overrides = () => join(fixture().home, "fake-gh-review-threads.json");
test.afterAll(() => rmSync(overrides(), { force: true }));

const THREAD = {
  id: "PRRT_cache_ttl",
  isResolved: false,
  isOutdated: false,
  path: "packages/api/src/cache.ts",
  line: 1,
  diffSide: "RIGHT",
  comments: {
    nodes: [
      {
        id: "PRRC_cache_ttl",
        body: "Does this map ever drop old keys?",
        createdAt: "2026-08-14T09:10:00Z",
        url: "https://github.com/o/r/pull/401#r3",
        diffHunk: "@@ -0,0 +1 @@\n+const store = new Map<string, string>();",
        author: { login: "octocat", avatarUrl: null },
      },
    ],
  },
};

function draftReply(body: string): void {
  const { repo, home } = fixture();
  execFileSync(
    appBinary,
    ["agent-review", "reply", "--comment-id", THREAD.id, "--comment", body],
    { cwd: repo, env: { ...process.env, HOME: home } },
  );
}

test("reply-drafts: an agent's draft waits on the thread", async ({ page }) => {
  writeFileSync(overrides(), JSON.stringify({ 401: [THREAD] }));
  await openWorkspace(page, "feat/keyvalues-cache");
  await openTab(page, "Changes");
  await settle(page, 1500);
  await page.getByRole("button", { name: "packages/api/src/cache.ts", exact: true }).click();
  await expect(page.getByRole("button", { name: "Resolve", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send reply" })).toHaveCount(0);

  draftReply("Not yet. I added a 10 minute TTL, so setKey now drops expired keys.");
  // Drafts are read again every 10 seconds.
  await expect(page.getByRole("button", { name: "Send & resolve" })).toBeVisible({
    timeout: 15_000,
  });
  await capture(page, {
    name: "31-reply-drafts-01-draft",
    title: "A drafted reply under its GitHub thread",
    expectations: [
      "Under octocat's comment, a reply box holds 'Not yet. I added a 10 minute TTL…'",
      "A muted line above it says 'Drafted by an agent. Not posted yet.'",
      "Discard draft, Cancel, Send reply and Send & resolve sit on one row at the right, and only Send & resolve is filled",
    ],
  });

  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.getByRole("button", { name: "Show draft reply" }).click();
  await page.getByRole("button", { name: "Send & resolve" }).click();
  await expect(page.getByRole("button", { name: "Show review thread" })).toBeVisible();
  await capture(page, {
    name: "31-reply-drafts-02-sent",
    title: "The thread after Send & resolve",
    expectations: ["The thread is folded with a Resolved badge, and no reply box shows"],
  });
});
