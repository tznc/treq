// Cmd+click (Ctrl+click off macOS) on a link in a terminal opens it: a plain
// URL, a Markdown link's URL without its closing paren, a URL the terminal
// wrapped, a URL the program broke at the edge itself after an indent (as
// Claude Code does) and an OSC 8 hyperlink. A plain click opens nothing.
//
// Each case fills the whole shell with its links, so a click on the middle
// of the column lands on one. A fake `xdg-open` on the app's PATH records
// what the app opens.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { writeBin } from "../harness.ts";
import { capture } from "./capture.ts";
import { focusMain, openTab, pickFromMenu, row, settle } from "./helpers.ts";

// Sidebar rows are named by their PR title once the fake `gh` syncs.
const WORKSPACE = "feat: keyvalues cache";
const ESC = "\x1b";

test.describe.configure({ mode: "serial" });

test("terminal-links: Cmd+click opens the link under the pointer", async ({
  page,
}) => {
  const { root } = fixture();
  const opened = join(root, "opened.log");
  writeBin(
    join(root, "bin"),
    "xdg-open",
    `#!/bin/sh\nprintf '%s\\n' "$1" >> '${opened}'\n`,
  );
  const opens = () =>
    existsSync(opened)
      ? readFileSync(opened, "utf8").split("\n").filter(Boolean)
      : [];

  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await row(page, WORKSPACE).first().click({ timeout: 60_000 });
  await settle(page, 800);
  await openTab(page, "Commits");
  await row(page, WORKSPACE).first().hover();
  await pickFromMenu(page, row(page, WORKSPACE).first(), "Open shell");
  await settle(page, 2500);
  const shell = page.getByRole("group", { name: "Shell terminal" });
  await shell.click();
  const size = join(root, "size");
  await page.keyboard.type(`PS1=''; stty size > ${size}; clear\n`);
  await expect
    .poll(() => existsSync(size) && readFileSync(size, "utf8").trim())
    .toBeTruthy();
  const [lines = 0, cols = 0] = readFileSync(size, "utf8")
    .trim()
    .split(" ")
    .map(Number);

  /** Prints `text` over a cleared screen, without a prompt after it. */
  const show = async (text: string) => {
    const file = join(root, "screen.txt");
    writeFileSync(file, text);
    await shell.click();
    await page.keyboard.press("Enter"); // ends the last case's `read`
    await page.keyboard.type(`clear; cat ${file}; read -s\n`);
    await settle(page, 800);
  };
  const box = (await shell.boundingBox())!;
  const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const cmdClick = async () => {
    await page.keyboard.down("Control");
    await page.mouse.click(middle.x, middle.y);
    await page.keyboard.up("Control");
    await settle(page, 800);
  };
  /** Rows of `block` lines, as many as fit, each block numbered. */
  const fill = (rowsPer: number, block: (n: number) => string) =>
    Array.from({ length: Math.floor((lines - 1) / rowsPer) }, (_, n) =>
      block(n),
    ).join("");

  // A plain URL on every row.
  await show(
    fill(
      1,
      (n) => `https://example.com/plain/${n}/${"p".repeat(cols - 40)}/end\n`,
    ),
  );
  await page.mouse.click(middle.x, middle.y);
  await settle(page, 800);
  expect(opens(), "a plain click opens nothing").toEqual([]);
  await cmdClick();
  expect(opens().at(-1)).toMatch(
    /^https:\/\/example\.com\/plain\/\d+\/p+\/end$/,
  );
  await capture(page, {
    name: "46-terminal-links-01-plain",
    title: "Plain URLs; Ctrl+click opened the one under the pointer",
    expectations: [
      "The shell shows one https://example.com/plain/… URL per row",
    ],
  });

  // A Markdown link: the closing paren is not part of the URL.
  await show(
    fill(
      1,
      (n) => `(https://example.com/md_(a)/${n}/${"m".repeat(cols - 40)}) ok\n`,
    ),
  );
  await cmdClick();
  expect(opens().at(-1)).toMatch(/^https:\/\/example\.com\/md_\(a\)\/\d+\/m+$/);

  // Wrapped by the terminal: four rows, one URL.
  const soft = (n: number) => {
    const head = `https://example.com/soft/${n}/`;
    return `${head}${"s".repeat(4 * cols - 8 - head.length)}/end ok\n`;
  };
  await show(fill(4, soft));
  await cmdClick();
  expect(opens().at(-1)).toMatch(
    /^https:\/\/example\.com\/soft\/\d+\/s+\/end$/,
  );
  expect(opens().at(-1)!.length).toBe(4 * cols - 4);

  // Broken at the edge by the program, each row indented two columns.
  const hard = (n: number) => {
    const url = `https://example.com/hard/${n}/${"h".repeat(3 * (cols - 2) - 40)}/end`;
    const rows = url.match(new RegExp(`.{1,${cols - 2}}`, "g"))!;
    return rows
      .map((r, i) => `  ${r}${i === rows.length - 1 ? ") ok" : ""}\n`)
      .join("");
  };
  await show(fill(3, hard));
  await cmdClick();
  expect(opens().at(-1)).toMatch(
    /^https:\/\/example\.com\/hard\/\d+\/h+\/end$/,
  );
  await capture(page, {
    name: "46-terminal-links-02-hard-wrapped",
    title: "URLs a program broke at the edge, as Claude Code does",
    expectations: [
      "Each URL runs to the right edge and goes on after a two-column indent",
    ],
  });

  // OSC 8: the label is not a URL, the link is.
  const label = "Rules.sync_rule/1 re-reads the rule "
    .repeat(cols)
    .slice(0, cols - 1);
  await show(
    fill(
      1,
      () =>
        `${ESC}]8;;https://example.com/osc8${ESC}\\${label}${ESC}]8;;${ESC}\\\n`,
    ),
  );
  await cmdClick();
  expect(opens().at(-1)).toBe("https://example.com/osc8");
  await capture(page, {
    name: "46-terminal-links-03-osc8",
    title: "OSC 8 hyperlinks: Ctrl+click opened the link behind the label",
    expectations: [
      "Each row reads 'Rules.sync_rule/1 re-reads the rule' with no URL shown",
    ],
  });
  expect(opens()).toHaveLength(5);

  // Holding Ctrl underlines every link, and only links.
  await show(
    [
      "Plain text has no link.",
      "- Backends: sync (https://github.com/o/r/blob/main/lib/backends.ex#L930-L941) re-reads",
      `- Rules: ${ESC}]8;;https://github.com/o/r/blob/main/lib/rules.ex${ESC}\\Rules.sync_rule/1${ESC}]8;;${ESC}\\ re-reads the rule`,
      `  https://example.com/hard/${"h".repeat(cols - 27)}`,
      "  /end) and more prose",
      "",
    ].join("\n"),
  );
  await capture(page, {
    name: "46-terminal-links-04-released",
    title: "Links before Ctrl is down",
    expectations: ["No text in the shell is underlined"],
  });
  await page.keyboard.down("Control");
  await settle(page, 500);
  await capture(page, {
    name: "46-terminal-links-05-ctrl-held",
    title: "Ctrl held: every link is underlined",
    expectations: [
      "The github.com URL is underlined, without its parentheses",
      "Rules.sync_rule/1 is underlined; 're-reads the rule' and the plain text are not",
      "The URL broken at the edge is underlined on both rows, from https to /end",
    ],
  });
  await page.keyboard.up("Control");
  await settle(page, 500);
});
