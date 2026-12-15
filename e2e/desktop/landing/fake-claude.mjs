// A stand-in for `claude` in the landing capture and the demo video: plays a
// scripted Claude Code session (welcome box, prompt, spinner, tool calls, a
// diff, the idle input box) at a human pace, then waits like the real CLI.
// `session()` is the script, so tests can read it without a terminal.
import { appendFileSync } from "node:fs";

export const DEFAULT_PROMPT = "Handle empty event_message in postEvent";

const ESC = "\x1b[";
const rgb = (r, g, b) => (s) => `${ESC}38;2;${r};${g};${b}m${s}${ESC}39m`;
const bg = (r, g, b) => (s) => `${ESC}48;2;${r};${g};${b}m${s}${ESC}49m`;
const claude = rgb(215, 119, 87);
const green = rgb(78, 186, 101);
const red = rgb(255, 107, 128);
const dim = (s) => `${ESC}2m${s}${ESC}22m`;
const bold = (s) => `${ESC}1m${s}${ESC}22m`;
const added = bg(34, 92, 43);
const removed = bg(122, 41, 54);
const SPINNER = ["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];

/** The prompt treq appends after the flags, if any. */
export function promptFrom(argv) {
  const last = argv.at(-1);
  if (!last || last.startsWith("-")) return undefined;
  const before = argv.at(-2);
  if (before?.startsWith("--") && !before.includes("=")) return undefined;
  return last;
}

/** Cuts plain `text` to `n` columns. */
const fit = (text, n) => ([...text].length > n ? `${[...text].slice(0, n - 1).join("")}…` : text);
/** Columns `text` takes on screen, escapes aside. */
const cols = (text) => [...text.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "")].length;

/** A rounded box `width` columns wide around `lines`, each already short enough. */
function box(lines, width) {
  const inner = width - 4;
  const row = (l) => `${dim("│")} ${l}${" ".repeat(Math.max(0, inner - cols(l)))} ${dim("│")}\n`;
  return `${dim(`╭${"─".repeat(width - 2)}╮`)}\n${lines.map(row).join("")}${dim(`╰${"─".repeat(width - 2)}╯`)}\n`;
}

/**
 * The session, as steps: wait `ms`, then write `out`.
 * @param {{ prompt: string, cwd: string, cols: number }} options
 * @returns {{ ms: number, out: string }[]}
 */
export function session({ prompt, cwd, cols }) {
  const width = Math.min(cols, 72);
  const steps = [];
  const say = (ms, out) => steps.push({ ms, out });
  /** A spinner line redrawn in place for `ms`, then cleared. */
  const spin = (verb, ms, tokens) => {
    const frames = Math.round(ms / 120);
    for (let i = 0; i < frames; i++) {
      const secs = Math.floor((i * 120) / 1000);
      const status = fit(`${verb}… (${secs}s · ↑ ${(tokens * (i + 1)) / frames | 0} tokens · esc to interrupt)`, width - 2);
      say(i === 0 ? 0 : 120, `\r${ESC}2K${claude(SPINNER[i % SPINNER.length])} ${claude(status)}`);
    }
    say(120, `\r${ESC}2K`);
  };
  const tool = (name, arg, result) =>
    `${green("⏺")} ${bold(name)}(${fit(arg, width - name.length - 5)})\n  ${dim("⎿")}  ${result}\n\n`;
  const text = (s) => `${"⏺"} ${fit(s, width - 2)}\n\n`;
  const diff = (n, sign, code) => {
    const line = fit(`${String(n).padStart(4)} ${sign} ${code}`, width - 7);
    const paint = sign === "+" ? added : sign === "-" ? removed : (s) => s;
    return `       ${paint(line + " ".repeat(width - 7 - [...line].length))}\n`;
  };
  const file = "packages/web/src/lib/client.ts";

  // The startup header: the mascot in Claude orange, then version, model and cwd.
  const header = [
    [" ▐▛███▜▌", `${bold("Claude Code")} ${dim("v2.1.0")}`],
    ["▝▜█████▛▘", dim("Opus 5.5 · Claude Max")],
    ["  ▘▘ ▝▝", dim(fit(cwd, width - 11))],
  ];
  say(150, header.map(([art, info]) => `${claude(art.padEnd(9))}  ${info}\n`).join(""));
  say(250, `\n${dim(">")} ${fit(prompt, width - 2)}\n\n`);
  spin("Pondering", 900, 1200);
  say(0, text("I'll check how postEvent builds the event body."));
  say(250, tool("Read", file, `Read ${dim("14 lines")}`));
  spin("Noodling", 900, 2400);
  say(0, tool("Update", file, `Updated ${file.split("/").at(-1)} with ${bold("3")} additions and ${bold("1")} removal`).replace(/\n$/, ""));
  for (const [n, sign, code] of [
    [3, " ", "export async function postEvent(body) {"],
    [4, "-", "  const message = body.event_message;"],
    [4, "+", "  const message ="],
    [5, "+", '    typeof body.event_message === "string" && body.event_message'],
    [6, "+", "      ? body.event_message"],
    [7, "+", "      : JSON.stringify(body);"],
  ]) {
    say(70, diff(n, sign, code));
  }
  say(0, "\n");
  spin("Testing", 800, 3100);
  say(0, tool("Bash", "npm test -- client", `${green("✓")} client.test.ts ${dim("(2 tests)")} 1 passed`));
  spin("Wrapping up", 500, 3600);
  say(0, text("Done. postEvent falls back to the JSON body when it is empty."));
  say(150, box(["> "], width));
  say(0, `  ${dim("? for shortcuts")}${" ".repeat(Math.max(1, width - 35))}${dim("⏵⏵ accept edits on")}\n`);
  return steps;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

if (import.meta.url === `file://${process.argv[1]}`) {
  const argv = process.argv.slice(2);
  if (process.env.TREQ_FAKE_AGENT_LOG) appendFileSync(process.env.TREQ_FAKE_AGENT_LOG, `${argv.join(" ")}\n`);
  const steps = session({
    prompt: promptFrom(argv) ?? DEFAULT_PROMPT,
    cwd: process.cwd().replace(process.env.HOME ?? "\0", "~"),
    cols: process.stdout.columns || 80,
  });
  process.stdout.write(`${ESC}?25l`); // the real CLI hides the cursor
  for (const step of steps) {
    await sleep(step.ms);
    process.stdout.write(step.out);
  }
  // Wait for input like the interactive CLI.
  process.stdin.resume();
}
