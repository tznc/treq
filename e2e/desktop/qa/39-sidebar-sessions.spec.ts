// The sidebar's SESSIONS section and the terminal header's links: an agent
// links itself to more workspaces with `treq agent link`, run here with the
// environment of its terminal.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { ALERTING, MARKETING, STACK_PARENT } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openWorkspace, pickFromMenu, ready, row, settle, title } from "./helpers.ts";

/** The environment and directory of every running agent terminal. */
function agentTerminals(): { env: NodeJS.ProcessEnv; id: string }[] {
  const found = new Map<string, NodeJS.ProcessEnv>();
  for (const pid of readdirSync("/proc").filter((p) => /^\d+$/.test(p))) {
    let raw: string;
    try {
      raw = readFileSync(`/proc/${pid}/environ`, "utf8");
    } catch {
      continue; // The process ended, or is another user's.
    }
    const env = Object.fromEntries(raw.split("\0").map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]));
    if (env.TREQ_PTY_SESSION_ID?.startsWith("session-")) found.set(env.TREQ_PTY_SESSION_ID, env);
  }
  return [...found].map(([id, env]) => ({ id, env })).sort((a, b) => a.id.localeCompare(b.id));
}

test("sidebar sessions: links group under each session", async ({ page }) => {
  await ready(page);
  for (const branch of [STACK_PARENT, ALERTING]) {
    await openWorkspace(page, branch);
    await pickFromMenu(page, row(page, branch), "Start agent");
    await settle(page, 2500);
  }
  const sessions = page.getByRole("group", { name: "Sessions" });
  await expect(sessions).toBeVisible();
  await capture(page, {
    name: "39-sessions-started",
    title: "Two agent sessions, each over the workspace it started in",
    expectations: [
      "SESSIONS sits above WORKSPACES with two sessions, the second one selected",
      "Each session shows its workspace nested under it, the selected one in grey under its blue session",
      "WORKSPACES drops the second session's workspace but keeps the first's, whose stack is only partly shown",
    ],
  });

  const [first] = agentTerminals();
  if (!first) throw new Error("no agent terminal is running");
  const repo = first.env.PWD?.split("/.treq/")[0];
  const link = (...args: string[]) =>
    execFileSync(appBinary, ["agent", "link", ...args], { cwd: repo, env: first.env, encoding: "utf8" });
  link(MARKETING);
  expect(link(".", "-r", "docs-site")).toContain("docs-site: home repository");
  expect(link("--linear-issue", "ENG-12", "--github-issue", "12", "--github-pr", "388")).toMatch(
    /linear-issue: ENG-12\n  github-issue: .+\/.+#12\n  github-pr: .+\/.+#388/,
  );
  await page.getByRole("button", { name: "6 linked" }).click();
  await expect(page.getByRole("button", { name: `Go to ${title(MARKETING)}` })).toBeVisible();
  await expect(page.getByRole("button", { name: "Go to docs-site" })).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "39-sessions-linked",
    title: "The first session linked to a stacked workspace, docs-site's home, two issues and a PR",
    expectations: [
      "The first session shows ENG-12, event-bus#12 and PR event-bus#388, then event-bus's two stacked workspaces joined by an elbow, then docs-site's home",
      "Its terminal header says 6 linked, over a list of the two workspaces, docs-site, the two issues and the PR",
      "WORKSPACES no longer lists the stack that the first session now shows whole",
    ],
  });

  await page.getByRole("button", { name: /^Collapse Claude/ }).first().click();
  await settle(page, 500);
  await capture(page, {
    name: "39-sessions-folded",
    title: "The first session folded",
    expectations: [
      "The first session is one row with a right chevron; the second still shows its workspace",
      "WORKSPACES lists the first session's stack again",
    ],
  });
});
