// The move-aware diff (the "Move-aware diff" preview, on in dev builds):
// code moved between files collapses to one "moved to" row at its source
// and shows its origin at its destination; a file whose lines all moved is
// its header alone, with one label ("Merged into …", "Split into N files")
// whose popover lists where they went, and still opens to its lines; the
// list says how many less lines there are to review; and picking lines, or
// a file's header, opens their history across the workspace's commits.
//
// The cache workspace gets two commits (rules, labels and a monitor),
// then a working copy that moves matchRule() into filters.ts, merges
// labels.ts into filters.ts and splits monitor.ts into three files.
import { execFileSync } from "node:child_process";
import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { appBinary } from "../env.ts";
import { appEnv } from "../harness.ts";
import { CACHE, workspaceDir, writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const MATCH_RULE = `export function matchRule(rule: Rule, line: string): boolean {
  const text = line.toLowerCase();
  if (rule.level && !text.includes(rule.level)) {
    return false;
  }
  return rule.words.every((word) => text.includes(word.toLowerCase()));
}
`;

const SEVERITY = `export function severityOf(line: string): Severity {
  if (line.includes("panic")) return "critical";
  if (line.includes("error")) return "high";
  if (line.includes("warn")) return "medium";
  return "low";
}
`;

const RULES = `export type Rule = { level?: string; words: string[] };
export type Severity = "critical" | "high" | "medium" | "low";

${MATCH_RULE}
${SEVERITY}`;

const LABELS = `/** A label's text colour for its background. */
export function labelText(bg: { r: number; g: number; b: number }): string {
  const luma = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
  return luma > 140 ? "#000000" : "#ffffff";
}

export function labelChip(name: string, color: string): string {
  return \`<span style="background:\${color}">\${name}</span>\`;
}
`;

const FILTERS = `export const FILTERS_VERSION = 1;

export function byProvider(provider: string, line: string): boolean {
  return line.startsWith(\`[\${provider}]\`);
}
`;

const WATCH = `export function watchStream(stream: string[], onLine: (line: string) => void): number {
  let seen = 0;
  for (const line of stream) {
    onLine(line.trimEnd());
    seen += 1;
  }
  return seen;
}
`;

const POLL = `export async function pollEndpoint(url: string, every: number): Promise<string[]> {
  const response = await fetch(url, { headers: { accept: "text/plain" } });
  const body = await response.text();
  await new Promise((resolve) => setTimeout(resolve, every));
  return body.split("\\n").filter((line) => line.length > 0);
}
`;

const REPORT = `export function reportCounts(counts: Map<string, number>): string {
  const rows = [...counts.entries()].sort((a, b) => b[1] - a[1]);
  const lines = rows.map(([name, n]) => \`\${name.padEnd(20)} \${String(n).padStart(6)}\`);
  return ["provider             count", ...lines].join("\\n");
}
`;

/** Commits the alerting workspace's working copy with the `treq` CLI. */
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

function write(file: string, text: string): void {
  writeInWorkspace(fixture().repo, CACHE, `packages/api/src/${file}`, text);
}

function remove(file: string): void {
  rmSync(join(workspaceDir(fixture().repo, CACHE), "packages/api/src", file));
}

async function seedStack(): Promise<void> {
  write("rules.ts", RULES);
  write("labels.ts", LABELS);
  write("filters.ts", FILTERS);
  write("monitor.ts", `${WATCH}\n${POLL}\n${REPORT}`);
  commit("feat: alerting rules, labels and monitor");
  write("rules.ts", RULES.replace("text.includes(rule.level)", "text.startsWith(rule.level)"));
  commit("fix: match a rule's level at the line's start");
  // The working copy: move, merge, split.
  const tuned = MATCH_RULE.replace("text.includes(rule.level)", "text.startsWith(rule.level)");
  write("rules.ts", RULES.replace(`${MATCH_RULE}\n`, ""));
  write(
    "filters.ts",
    `import type { Rule } from "./rules";\n\n${FILTERS}\n${tuned.replace("line.toLowerCase()", "line.trim().toLowerCase()")}\n${LABELS.replace("luma > 140", "luma > 128")}`,
  );
  remove("labels.ts");
  remove("monitor.ts");
  write("monitor/watch.ts", WATCH);
  write("monitor/poll.ts", POLL);
  write("monitor/report.ts", REPORT);
}

/** Hides committed work, if it shows, so files read as the working copy changed them. */
async function workingCopyOnly(page: Page): Promise<void> {
  const hide = page.getByRole("checkbox", { name: "Hide", checked: false });
  if ((await hide.count()) > 0) await hide.click();
}

/** Opens `file`'s card from the file list, then scrolls until `name` shows. */
async function reveal(page: Page, file: string, name: string): Promise<void> {
  await page.getByRole("button", { name: `packages/api/src/${file}`, exact: true }).click();
  await settle(page, 800);
  const target = page.getByRole("button", { name, exact: true });
  for (let i = 0; i < 12 && (await target.count()) === 0; i += 1) {
    await page.mouse.move(700, 500);
    await page.mouse.wheel(0, 300);
    await settle(page, 400);
  }
  await expect(target.first()).toBeVisible();
}

test("move-aware diff: the preview switch", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Feature preview" }).click();
  await page.mouse.move(1000, 860);
  await settle(page, 1200);
  await expect(page.getByRole("button", { name: "Move-aware diff docs" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-01-preview-switch",
    title: "Settings: the Move-aware diff preview",
    expectations: [
      "A 'Move-aware diff' row with a Docs button and a switch",
      "The switch is on (dev builds turn every preview on; release builds ship it off)",
    ],
  });
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await settle(page, 800);
});

test("move-aware diff: moves, merges and splits", async ({ page }) => {
  await seedStack();
  // The whole diff fits the window at 60%: gpui-kit leaves rows laid out
  // below the viewport but never painted half-recorded, and a query that
  // reaches their Viewed checkbox panics (it does on main too).
  for (let i = 0; i < 8; i += 1) await page.keyboard.press(`${mod}+-`);
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  // The working copy's own diff: with committed work shown, a file the
  // branch added reads against trunk, where it never existed.
  await workingCopyOnly(page);
  await settle(page, 2500);
  await reveal(page, "labels.ts", "Merged into packages/api/src/filters.ts");
  await capture(page, {
    name: "21-move-aware-02-merge-and-split",
    title: "Files whose lines all moved are their header alone",
    expectations: [
      "labels.ts's card is its header alone: 'Deleted', then a purple 'Merged into packages/api/src/filters.ts' label with a converge icon and a chevron, and no body below",
      "monitor.ts's card is its header alone, with 'Deleted' and a purple 'Split into 3 files' label with a split icon",
      "The changes list has no A/M/D letters: each row shows counts (purple →N, amber ±N, green +N, red −N); labels.ts and monitor.ts are struck through",
    ],
  });
  const summary = page.getByRole("button", { name: /^\d+% less lines to review$/ });
  await expect(summary).toBeVisible();
  await summary.click();
  await settle(page, 600);
  await expect(page.getByRole("dialog", { name: "Fewer lines to review" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-12-review-breakdown",
    title: "The review summary and what took the lines away",
    expectations: [
      "At the foot of the changes column, a small purple donut, then 'N%' in purple and 'less lines to review'",
      "A popover lists the lines in a plain diff, the moved lines collapsed, the lines they replaced collapsed, and '= N lines to review'",
      "A 'By file' section lists each file with how many fewer lines it has, the count never cut off",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 400);
  await expect(page.getByRole("dialog", { name: "Fewer lines to review" })).toHaveCount(0);
  await page.getByRole("button", { name: "Merged into packages/api/src/filters.ts" }).click();
  await settle(page, 600);
  await expect(page.getByRole("dialog", { name: "Merged into packages/api/src/filters.ts" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-13-merged-popover",
    title: "'Merged into' lists where the lines went",
    expectations: [
      "A popover under the label lists packages/api/src/filters.ts with its line range",
      "The row shows how many lines went there and how alike they are",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 400);
  await page.getByTestId("collapse-packages/api/src/labels.ts").click();
  await settle(page, 800);
  await expect(page.getByRole("button", { name: "Collapse packages/api/src/labels.ts" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-14-merged-expanded",
    title: "A file whose lines all moved still opens to its lines",
    expectations: [
      "labels.ts's chevron points down and its card shows its removed lines below the header",
      "The 'Merged into' label stays in the header",
    ],
  });
  await page.getByTestId("collapse-packages/api/src/labels.ts").click();
  await settle(page, 600);
  await page.getByRole("button", { name: "Split into 3 files" }).click();
  await settle(page, 600);
  await expect(page.getByRole("dialog", { name: "Split into 3 files" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-03-split-popover",
    title: "'Split into 3 files' lists the files",
    expectations: [
      "A popover under the label lists monitor/watch.ts, monitor/poll.ts and monitor/report.ts",
      "Each file shows how many lines it took",
    ],
  });
  await page.getByRole("button", { name: "Go to packages/api/src/monitor/poll.ts" }).click();
  await settle(page, 800);
  await expect(page.getByRole("dialog", { name: "Split into 3 files" })).toHaveCount(0);
  await capture(page, {
    name: "21-move-aware-04-split-go-to",
    title: "Picking a file scrolls to it",
    expectations: [
      "The popover is closed",
      "monitor/poll.ts's card is in view, its 6 lines shown as one closed row '6 lines moved unchanged from packages/api/src/monitor.ts:10–15'",
    ],
  });
});

test("move-aware diff: a moved function", async ({ page }) => {
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await settle(page, 1500);
  await reveal(page, "rules.ts", "8 lines moved to packages/api/src/filters.ts lines 9 to 16");
  await capture(page, {
    name: "21-move-aware-05-moved-to",
    title: "The source of a move collapses to one row",
    expectations: [
      "rules.ts shows one purple row 'lines 4–11 · function matchRule moved to packages/api/src/filters.ts:9–16' instead of eight red lines",
      "The destination range is an underlined link, '94% alike' is muted text, and there is no edited badge",
    ],
  });
  await page.getByRole("button", { name: "8 lines moved to packages/api/src/filters.ts lines 9 to 16" }).click();
  await settle(page, 800);
  await capture(page, {
    name: "21-move-aware-06-moved-from",
    title: "The destination of a move",
    expectations: [
      "filters.ts lines 9–16 have a purple left edge; the edited lines (trim, startsWith) stay shown with their old words struck through in amber",
      "The unchanged lines after the edits fold into one purple row saying how many lines moved unchanged and from where in rules.ts",
      "The merged-in labels.ts lines fold around their one edited line (140 → 128), which stays shown",
    ],
  });
  await reveal(page, "rules.ts", "8 lines moved to packages/api/src/filters.ts lines 9 to 16");
  await page.getByRole("link", { name: "Pick packages/api/src/filters.ts lines 9 to 16" }).click();
  await settle(page, 2500);
  await expect(page.getByRole("region", { name: "Block history" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-10-link-picks-range",
    title: "The moved-to link picks the lines it names",
    expectations: [
      "filters.ts lines 9–16 are selected in the diff",
      "The Block history panel is open for packages/api/src/filters.ts:9–16",
    ],
  });
});

test("move-aware diff: raw diff", async ({ page }) => {
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await settle(page, 1500);
  const raw = page.getByRole("checkbox", { name: "Show raw diff" });
  await raw.click();
  await settle(page, 1200);
  await expect(page.getByRole("button", { name: /moved to packages\/api\/src\/filters\.ts/ })).toHaveCount(0);
  await capture(page, {
    name: "21-move-aware-16-raw-diff",
    title: "Show raw diff: every changed line, unfolded",
    expectations: [
      "'Show raw diff' is checked in the bar above the diff",
      "No purple moved or merged rows: filters.ts shows every added line in green, and deleted files show the plain 'File deleted' placeholder",
    ],
  });
  await raw.click();
  await settle(page, 1200);
  await expect(page.getByRole("checkbox", { name: "Show raw diff", checked: false })).toBeVisible();
});

test("move-aware diff: line history", async ({ page }) => {
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await settle(page, 1500);
  await reveal(page, "filters.ts", "Line 10 of packages/api/src/filters.ts, moved from packages/api/src/rules.ts line 5");
  await page
    .getByRole("button", {
      name: "Line 10 of packages/api/src/filters.ts, moved from packages/api/src/rules.ts line 5",
    })
    .click();
  await page.keyboard.down("Shift");
  await page
    .getByRole("button", {
      name: "Line 14 of packages/api/src/filters.ts, moved from packages/api/src/rules.ts line 9",
    })
    .click();
  await page.keyboard.up("Shift");
  await settle(page, 2500);
  await expect(page.getByRole("region", { name: "Block history" })).toBeVisible();
  await expect(page.getByRole("status", { name: "Step 3 of 3" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-07-history-latest",
    title: "Block history of a picked range, newest step",
    expectations: [
      "A docked panel reads 'Block history · 5 lines' with a close button, and packages/api/src/filters.ts:10–14 under it",
      "A row of dots: #1 Added (green), #2 Edited (amber), #3 Moved (purple, filled); '#3 Working copy  Moved from packages/api/src/rules.ts · edited' below",
      "A numbered diff, then 'Through the stack: added, edited, moved · edited in 2 commits'",
    ],
  });
  await page.getByRole("button", { name: /^Step 2 of 3:/ }).click();
  await settle(page, 500);
  await expect(page.getByRole("status", { name: "Step 2 of 3" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-08-history-edited",
    title: "Line history: the commit that edited the lines",
    expectations: [
      "The #2 dot is filled: '#2 fix: match a rule's level at the line's start', Edited",
      "Under the dots, a dotted purple arrow runs from a round handle under #1 to #2",
      "The diff shows includes → startsWith as one removed and one added line",
    ],
  });
  await page.getByRole("button", { name: /^Step 3 of 3:/ }).click();
  await settle(page, 500);
  await page.getByRole("button", { name: /^Compare with #1 / }).click();
  await settle(page, 500);
  await expect(page.getByRole("slider", { name: /^Compare with #1 / })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-09-history-against-first",
    title: "Line history: the newest step compared with the first",
    expectations: [
      "The dotted arrow now starts under #1 and points at #3; there are no tabs",
      "The diff shows every change since #1: the edit to startsWith and the trim() added in the move",
    ],
  });
});

test("move-aware diff: a file's history", async ({ page }) => {
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await settle(page, 1500);
  const close = page.getByRole("button", { name: "Close block history" });
  if ((await close.count()) > 0) await close.click();
  await reveal(page, "labels.ts", "Show the history of packages/api/src/labels.ts");
  await page.getByRole("button", { name: "Show the history of packages/api/src/labels.ts" }).click();
  await settle(page, 2500);
  await expect(page.getByRole("region", { name: "Block history" })).toBeVisible();
  await capture(page, {
    name: "21-move-aware-15-file-history",
    title: "A file's header opens its history",
    expectations: [
      "The docked panel reads 'File history' with packages/api/src/labels.ts under it",
      "Its steps end at the last commit that had labels.ts: the deleted file's history stops there, with no working-copy step",
    ],
  });
});

/** mulberry32: a chaos run repeats for a seed. */
function seeded(seed: number): () => number {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = seed;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Chaos: a seeded run of clicks on the move-aware controls (moved and merged
// rows, links, history steps, the split label), clicks and wheel anywhere
// over the diff and the panel, and keys. After every step the app answers,
// the Changes tab still shows, at most one block history is open and the
// app log has no `panicked`. `SEED` and `CHAOS_STEPS` vary the run.
test("move-aware diff: chaos", async ({ page }) => {
  test.setTimeout(900_000);
  const seed = Number(process.env.SEED ?? 21);
  const random = seeded(seed);
  const pick = <T,>(items: T[]): T => items[Math.floor(random() * items.length)] as T;
  const between = (lo: number, hi: number) => lo + Math.floor(random() * (hi - lo));
  const logFile = join(fixture().root, "app.log");
  const panics = () => (readFileSync(logFile, "utf8").match(/panicked/g) ?? []).length;
  const before = panics();
  const trail: string[] = [];
  const controls = page.getByRole("button", {
    name: /moved|merged|Merged into|Split into|less lines to review|^Show the history of |^Go to |^Step \d|Compare with|Close block history|^Line \d+ of /,
  });
  const links = page.getByRole("link", { name: /^Pick / });
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await workingCopyOnly(page);
  await settle(page, 1500);
  for (let i = 0; i < Number(process.env.CHAOS_STEPS ?? 80); i += 1) {
    const kind = pick(["control", "control", "control", "link", "click", "wheel", "wheel", "key"]);
    if (kind === "control" || kind === "link") {
      const all = await (kind === "link" ? links : controls).all();
      const visible = [];
      for (const c of all) {
        const box = await c.boundingBox();
        if (box && box.y > 100 && box.y + box.height < 880 && box.width > 0) visible.push(c);
      }
      if (visible.length === 0) continue;
      const target = pick(visible);
      // The control can unmount between listing and reading: note it in the trail.
      const label = await target.getAttribute("aria-label").catch((e: Error) => {
        trail.push(`(label unread: ${e.message})`);
        return null;
      });
      const name = label ?? (await target.textContent());
      const shift = random() < 0.25;
      if (shift) await page.keyboard.down("Shift");
      await target.click({ timeout: 5000 }).catch(() => trail.push("(missed)"));
      if (shift) await page.keyboard.up("Shift");
      trail.push(`${shift ? "shift-" : ""}${kind} ${name}`);
    } else if (kind === "click") {
      const [x, y] = [between(560, 1390), between(140, 880)];
      await page.mouse.click(x, y);
      trail.push(`click ${x},${y}`);
    } else if (kind === "wheel") {
      const dy = pick([-1, 1]) * pick([200, 800, 3000]);
      await page.mouse.move(between(600, 1300), between(200, 800));
      await page.mouse.wheel(0, dy);
      trail.push(`wheel ${dy}`);
    } else {
      const key = pick(["Escape", "Escape", "ArrowDown", "ArrowUp", "Shift+ArrowDown", "PageDown", "Home", "End"]);
      await page.keyboard.press(key);
      trail.push(`key ${key}`);
    }
    await settle(page, 250);
    const why = `seed ${seed} after:\n${trail.join("\n")}`;
    await expect(page.getByRole("tab", { name: "Changes" }), why).toBeVisible({ timeout: 15_000 });
    expect(await page.getByRole("region", { name: "Block history" }).count(), why).toBeLessThanOrEqual(1);
    expect(panics(), why).toBe(before);
  }
  console.log(`move-aware chaos seed=${seed}:\n${trail.join("\n")}`);
  await capture(page, {
    name: "21-move-aware-11-after-chaos",
    title: "After a chaos run",
    expectations: [
      "The Changes tab still shows the move-aware diff: purple moved rows, the file list's counts",
      "Nothing is clipped, overlapping or blank",
    ],
  });
});
