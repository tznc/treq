// Navigation the QA specs share. Every spec starts from `ready`, so one
// area can run alone (`--grep`).
import { execFileSync } from "node:child_process";
import { expect, type Page } from "@playwright/test";
import { mod } from "../fixture.ts";
import { prs } from "../landing/fake-gh-prs.mjs";

export { mod };

const scale = Number(process.env.GDK_SCALE ?? "2");

/** The fixture PR title a workspace on `branch` takes as its name. */
const prTitles = new Map<string, string>(prs.map((pr) => [pr.headRefName, pr.title]));

/**
 * A sidebar row: a workspace (by branch) or a home row (by repo name). A
 * workspace on a fixture PR's branch is named by the PR's title once PR
 * sync runs, so either name matches.
 */
export function row(page: Page, name: string, options: { selected?: boolean } = {}) {
  const byName = page.getByRole("button", { name, exact: true, ...options });
  const title = prTitles.get(name);
  return title
    ? // A commit row can share the PR's title; the sidebar row comes first.
      byName.or(page.getByRole("button", { name: title, exact: true, ...options })).first()
    : byName;
}

/** The window is up on the demo repository, at the QA window size. */
export async function ready(page: Page): Promise<void> {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  // Park the real X pointer too (see `xPointer`): GPUI also sees it.
  execFileSync("xdotool", ["mousemove", String(140 * scale), String(880 * scale)]);
  await expect(
    page.getByRole("button", { name: "Command palette" }),
  ).toBeVisible({ timeout: 60_000 });
  await expect(row(page, "feat/empty-event-message")).toBeVisible({
    timeout: 60_000,
  });
}

/**
 * Gives the repo window the X input focus explicitly. Under Xvfb there is
 * no window manager, so focus follows the pointer (PointerRoot): moving
 * the real pointer into a popup menu would take focus from the repo
 * window, and menus close when it loses focus. With the focus set on the
 * window itself, the pointer can enter a menu and click its items.
 */
export function focusMain(): void {
  const ids = execFileSync("xdotool", ["search", "--onlyvisible", "--name", "^Treq - "])
    .toString()
    .trim()
    .split("\n");
  if (ids[0]) execFileSync("xdotool", ["windowfocus", "--sync", ids[0]]);
}

/**
 * The open popup (menu or popover) in the repo window's logical pixels:
 * the largest visible window other than the root and the repo window.
 */
export function popupBox(): { x: number; y: number; w: number; h: number } | null {
  const ids = execFileSync("xdotool", ["search", "--onlyvisible", "--class", ""])
    .toString()
    .trim()
    .split("\n");
  let best: { x: number; y: number; w: number; h: number } | null = null;
  for (const id of ids) {
    const g = execFileSync("xdotool", ["getwindowgeometry", "--shell", id]).toString();
    const v = Object.fromEntries(g.trim().split("\n").map((l) => l.split("=")));
    const x = Number(v.X) / scale;
    const y = Number(v.Y) / scale;
    const w = Number(v.WIDTH) / scale;
    const h = Number(v.HEIGHT) / scale;
    if (w < 20 || h < 20 || (x === 0 && y === 0 && w >= 1400)) continue;
    if (!best || w * h > best.w * best.h) best = { x, y, w, h };
  }
  return best;
}

/**
 * The open menu (context menu or dropdown), drawn in the repo window, in
 * its logical pixels, or null when none is. The same box `popupBox` gave
 * for a menu's own window under Xvfb, where no compositor means no shadow
 * room around it, so row offsets from that box still hold.
 */
export async function menuBox(
  page: Page,
): Promise<{ x: number; y: number; w: number; h: number } | null> {
  const box = await page
    .getByTestId("popup-menu")
    .boundingBox({ timeout: 3000 })
    .catch(() => {
      // The wait times out when no menu is open: that is the null answer.
      return null;
    });
  return box && { x: box.x, y: box.y, w: box.width, h: box.height };
}

/**
 * The demo repository's home view. Only the selected repository's home row
 * has an accessible name (its branch, "main").
 */
export async function home(page: Page): Promise<void> {
  await ready(page);
  await page.keyboard.press("Escape");
  // The on-screen repository's home row is named by its branch; with
  // several repositories it heads that repository's group.
  await row(page, "main").first().click();
  await expect(page.getByRole("tab", { name: "Code" })).toBeVisible();
  await page.waitForTimeout(800);
}

export async function openWorkspace(page: Page, branch: string): Promise<void> {
  await ready(page);
  await row(page, branch).click();
  await expect(row(page, branch, { selected: true })).toBeVisible();
  await page.waitForTimeout(800);
}

export async function openTab(page: Page, name: string): Promise<void> {
  await page.getByRole("tab", { name }).click();
  await expect(page.getByRole("tab", { name, selected: true })).toBeVisible();
  await page.waitForTimeout(1500);
}

/** Opens the palette (Ctrl+K), drawn over the repo window. */
export async function palette(page: Page): Promise<void> {
  await page.keyboard.press(`${mod}+k`);
  await expect(page.getByRole("textbox", { name: "Type a command or search…" })).toBeVisible();
}

/** Settles async reads (PR polls, diffs) before a shot. */
export function settle(page: Page, ms = 1200): Promise<void> {
  return page.waitForTimeout(ms);
}

/**
 * Moves (and with `click`, clicks that button) the real X pointer at a point given in
 * the repo window's logical pixels. Tooltips and toasts are popup windows
 * `page.mouse` does not reach, so hovering or clicking inside one goes
 * through `xdotool`. Assumes the repo window sits at the screen's
 * origin, as it does under Xvfb with no window manager.
 */
export async function xPointer(
  page: Page,
  x: number,
  y: number,
  click: false | 1 | 3 = false,
): Promise<void> {
  const args = ["mousemove", String(Math.round(x * scale)), String(Math.round(y * scale))];
  if (click) args.push("click", String(click));
  execFileSync("xdotool", args);
  await page.waitForTimeout(600);
}

/**
 * Closes a popover (Checks, Details, the checks badge) or a menu. Both draw
 * in the repo window and close on Escape; a real click outside, on an empty
 * part of the header row, closes whatever popup window is left.
 */
export async function dismissPopover(page: Page): Promise<void> {
  await page.keyboard.press("Escape");
  const visible = execFileSync("xdotool", ["search", "--onlyvisible", "--name", "."])
    .toString()
    .trim()
    .split("\n")
    .filter(Boolean);
  if (visible.length > 1) {
    focusMain();
    await xPointer(page, 760, 40, 1);
  }
  await page.waitForTimeout(500);
}


/**
 * A .catch handler for a chaos action that may miss: random input moves the
 * screen, so its target can close, move or be covered before Playwright
 * reaches it. The miss goes to the run's notes and stands in as null; the
 * run's liveness checks catch real breakage.
 */
export function noteMiss(note: (what: string) => void, action: string): (err: unknown) => null {
  return (err) => {
    note(`${action} missed: ${err instanceof Error ? err.message.split("\n")[0] : "non-Error rejection"}`);
    return null;
  };
}
