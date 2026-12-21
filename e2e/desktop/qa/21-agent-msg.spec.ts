// `treq agent msg`: one agent messages another through the CLI. The fake
// `claude` leaves text on its prompt line, so treq reads it as a draft and
// types nothing: the target's header shows a count and its terminal a
// banner. "Deliver" types the wake line.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { workspaceDir } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const SENDER = "feat/empty-event-message";
const TARGET = "feat/keyvalues-cache";

test.describe.configure({ mode: "serial" });

/** The running QA app's fixture directory. */
function fixtureRoot(): string {
  const roots = readdirSync(tmpdir())
    .filter((d) => d.startsWith("treq-qa-"))
    .map((d) => join(tmpdir(), d))
    .filter((d) => statSync(join(d, "qa-extra.json"), { throwIfNoEntry: false })?.isFile() ?? false)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  const root = roots[0];
  if (!root) throw new Error("no QA fixture");
  return root;
}

/** The running QA app's demo repository. */
function repoDir(): string {
  return JSON.parse(readFileSync(join(fixtureRoot(), "qa-extra.json"), "utf8")).repo;
}

/** How the app log says message `id` was delivered, if it was. */
function deliveryMode(id: string): string | undefined {
  const log = readFileSync(join(fixtureRoot(), "app.log"), "utf8");
  return log.match(new RegExp(`event=delivered id=${id} .*mode=(\\w+)`))?.[1];
}

type Agent = { handle: string; pty_id: string; workspace: string | null };

/** Runs `treq agent msg` in the repo, as the terminal `pty` when given. */
function msg(repo: string, args: string[], pty?: string): string {
  return execFileSync(appBinary, ["agent", "msg", ...args], {
    cwd: repo,
    env: { ...process.env, ...(pty ? { TREQ_PTY_SESSION_ID: pty } : {}) },
  }).toString();
}

test("agent msg: a waiting message shows a badge and a banner", async ({ page }) => {
  const repo = repoDir();
  for (const branch of [SENDER, TARGET]) {
    await openWorkspace(page, branch);
    await row(page, branch).hover();
    await pickFromMenu(page, row(page, branch), "Start agent");
    await settle(page, 3000);
  }
  await openTab(page, "Commits");

  const agents: Agent[] = JSON.parse(msg(repo, ["--list", "--json"])).agents;
  const sender = agents.find((a) => a.workspace === SENDER);
  const target = agents.find((a) => a.workspace === TARGET);
  expect(sender, JSON.stringify(agents)).toBeTruthy();
  expect(target, JSON.stringify(agents)).toBeTruthy();

  const sent = JSON.parse(msg(repo, [target!.handle, "rebase done?", "--json"], sender!.pty_id));
  expect(sent.targets[0].outcome).toBe("queued");
  await settle(page, 2500);

  await expect(page.getByRole("button", { name: "Deliver" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Show message" })).toHaveCount(0);
  await capture(page, {
    name: "21-agent-msg-banner",
    title: "A message waits while the prompt holds text",
    expectations: [
      "The target agent's terminal shows an amber banner naming the sender, with Deliver at its right",
      "The target's column header shows a count of 1 beside its search and close buttons",
      "Nothing was typed into the target's prompt",
    ],
  });

  await page.getByRole("button", { name: "Deliver" }).click();
  await settle(page, 1500);
  await capture(page, {
    name: "21-agent-msg-delivered",
    title: "Deliver types the wake line",
    expectations: [
      "The target terminal shows a [treq] line naming the sender and treq agent msg --inbox",
      "The message text itself is not typed into the terminal",
    ],
  });
});

// Claude Code 2.1 draws its prompt as `❯` and a no-break space. treq must
// read that as idle and type the wake line itself, without Deliver. The
// banner stays until the agent reads its inbox, which the fake never does.
const EMPTY = "feat/alerting-logs";
const SUGGESTION = "feat/event-ingest";

test("agent msg: Claude Code 2.1's idle prompt gets the wake line typed", async ({ page }) => {
  const repo = repoDir();
  writeFileSync(join(workspaceDir(repo, EMPTY), ".fake-claude-idle"), "empty");
  writeFileSync(join(workspaceDir(repo, SUGGESTION), ".fake-claude-idle"), "suggestion");
  for (const branch of [EMPTY, SUGGESTION]) {
    await openWorkspace(page, branch);
    await row(page, branch).hover();
    await pickFromMenu(page, row(page, branch), "Start agent");
    await settle(page, 3000);
  }

  const agents: Agent[] = JSON.parse(msg(repo, ["--list", "--json"])).agents;
  const sender = agents.find((a) => a.workspace === SENDER);
  for (const [branch, name, title] of [
    [EMPTY, "21-agent-msg-claude21-empty", "An empty Claude Code 2.1 prompt is woken"],
    [SUGGESTION, "21-agent-msg-claude21-suggestion", "A dim suggestion is not a draft: the prompt is woken"],
  ] as const) {
    const target = agents.find((a) => a.workspace === branch);
    expect(target, JSON.stringify(agents)).toBeTruthy();
    const sent = JSON.parse(msg(repo, [target!.handle, "rebase done?", "--json"], sender!.pty_id));
    expect(sent.targets[0].outcome).toBe("queued");
    await openWorkspace(page, branch);
    await expect.poll(() => deliveryMode(sent.id), { timeout: 10_000 }).toBe("wake");
    await settle(page, 1500);
    await capture(page, {
      name,
      title,
      expectations: [
        "The focused terminal shows the Claude Code 2.1 prompt: ❯ between two rules",
        "A [treq] line naming claude-1 and treq agent msg --inbox was typed with no Deliver click",
      ],
    });
  }
});
