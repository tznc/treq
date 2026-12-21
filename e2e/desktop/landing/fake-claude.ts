// A stand-in for `claude` in the landing capture and the demo video: plays a
// scripted Claude Code session (welcome box, prompt, spinner, tool calls, a
// diff, the idle input box) at a human pace, then waits like the real CLI.
// `session()` is the script, so tests can read it without a terminal.
import { appendFileSync, readFileSync } from "node:fs";

export const DEFAULT_PROMPT = "Handle empty event_message in postEvent";

const ESC = "\x1b[";
const rgb = (r: number, g: number, b: number) => (s: string) => `${ESC}38;2;${r};${g};${b}m${s}${ESC}39m`;
const bg = (r: number, g: number, b: number) => (s: string) => `${ESC}48;2;${r};${g};${b}m${s}${ESC}49m`;
const claude = rgb(215, 119, 87);
const green = rgb(78, 186, 101);
const dim = (s: string) => `${ESC}2m${s}${ESC}22m`;
const bold = (s: string) => `${ESC}1m${s}${ESC}22m`;
const added = bg(34, 92, 43);
const removed = bg(122, 41, 54);
const SPINNER = ["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];

/** The prompt treq appends after the flags, if any. */
export function promptFrom(argv: string[]): string | undefined {
  const last = argv.at(-1);
  if (!last || last.startsWith("-")) return undefined;
  const before = argv.at(-2);
  if (before?.startsWith("--") && !before.includes("=")) return undefined;
  return last;
}

/** Cuts plain `text` to `n` columns. */
const fit = (text: string, n: number) => ([...text].length > n ? `${[...text].slice(0, n - 1).join("")}…` : text);
/** Columns `text` takes on screen, escapes aside. */
const visible = (text: string) => [...text.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "")].length;

/** A rounded box `width` columns wide around `lines`, each already short enough. */
function box(lines: string[], width: number): string {
  const inner = width - 4;
  const row = (l: string) => `${dim("│")} ${l}${" ".repeat(Math.max(0, inner - visible(l)))} ${dim("│")}\n`;
  return `${dim(`╭${"─".repeat(width - 2)}╮`)}\n${lines.map(row).join("")}${dim(`╰${"─".repeat(width - 2)}╯`)}\n`;
}

/**
 * How the session ends. `box` is the boxed `> ` prompt the landing capture
 * shows. The others are Claude Code 2.1's prompt: `❯` and a no-break space
 * between two rules, empty, holding a dim suggestion, or holding a draft.
 */
export type Idle = "box" | "empty" | "suggestion" | "draft";

/** Claude Code 2.1's idle prompt, `width` columns wide. */
function prompt21(idle: Exclude<Idle, "box">, width: number): string {
  const rule = dim("─".repeat(width));
  const text =
    idle === "suggestion" ? dim("push both and open draft PRs") : idle === "draft" ? "now also squash the fixups" : "";
  return `${rule}\n❯\u00a0${text}\n${rule}\n  ${dim("⏵⏵ accept edits on (shift+tab to cycle)")}\n`;
}

export type Step = { ms: number; out: string };

/** The session, as steps: wait `ms`, then write `out`. */
export function session({
  prompt,
  cwd,
  cols,
  idle = "box",
}: {
  prompt: string;
  cwd: string;
  cols: number;
  idle?: Idle;
}): Step[] {
  const width = Math.min(cols, 72);
  const steps: Step[] = [];
  const say = (ms: number, out: string) => steps.push({ ms, out });
  /** A spinner line redrawn in place for `ms`, then cleared. */
  const spin = (verb: string, ms: number, tokens: number) => {
    const frames = Math.round(ms / 120);
    for (let i = 0; i < frames; i++) {
      const secs = Math.floor((i * 120) / 1000);
      const status = fit(`${verb}… (${secs}s · ↑ ${(tokens * (i + 1)) / frames | 0} tokens · esc to interrupt)`, width - 2);
      say(i === 0 ? 0 : 120, `\r${ESC}2K${claude(SPINNER[i % SPINNER.length] ?? "·")} ${claude(status)}`);
    }
    say(120, `\r${ESC}2K`);
  };
  const tool = (name: string, arg: string, result: string) =>
    `${green("⏺")} ${bold(name)}(${fit(arg, width - name.length - 5)})\n  ${dim("⎿")}  ${result}\n\n`;
  const text = (s: string) => `${"⏺"} ${fit(s, width - 2)}\n\n`;
  const diff = (n: number, sign: string, code: string) => {
    const line = fit(`${String(n).padStart(4)} ${sign} ${code}`, width - 7);
    const paint = sign === "+" ? added : sign === "-" ? removed : (s: string) => s;
    return `       ${paint(line + " ".repeat(width - 7 - [...line].length))}\n`;
  };
  const file = "packages/web/src/lib/client.ts";

  // The startup header: the mascot in Claude orange, then version, model and cwd.
  const header: [string, string][] = [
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
  const lines: [number, string, string][] = [
    [3, " ", "export async function postEvent(body) {"],
    [4, "-", "  const message = body.event_message;"],
    [4, "+", "  const message ="],
    [5, "+", '    typeof body.event_message === "string" && body.event_message'],
    [6, "+", "      ? body.event_message"],
    [7, "+", "      : JSON.stringify(body);"],
  ];
  for (const [n, sign, code] of lines) say(70, diff(n, sign, code));
  say(0, "\n");
  spin("Testing", 800, 3100);
  say(0, tool("Bash", "npm test -- client", `${green("✓")} client.test.ts ${dim("(2 tests)")} 1 passed`));
  spin("Wrapping up", 500, 3600);
  say(0, text("Done. postEvent falls back to the JSON body when it is empty."));
  if (idle !== "box") {
    say(150, prompt21(idle, width));
    return steps;
  }
  say(150, box(["> "], width));
  say(0, `  ${dim("? for shortcuts")}${" ".repeat(Math.max(1, width - 35))}${dim("⏵⏵ accept edits on")}\n`);
  return steps;
}

/** The idle prompt a test asked for in `<cwd>/.fake-claude-idle`, else `box`. */
function idleFrom(cwd: string): Idle {
  try {
    const want = readFileSync(`${cwd}/.fake-claude-idle`, "utf8").trim();
    return (["empty", "suggestion", "draft"] as const).find((i) => i === want) ?? "box";
  } catch {
    return "box";
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

if (import.meta.url === `file://${process.argv[1]}`) {
  const argv = process.argv.slice(2);
  if (process.env.TREQ_FAKE_AGENT_LOG) appendFileSync(process.env.TREQ_FAKE_AGENT_LOG, `${argv.join(" ")}\n`);
  const steps = session({
    prompt: promptFrom(argv) ?? DEFAULT_PROMPT,
    cwd: process.cwd().replace(process.env.HOME ?? "\0", "~"),
    cols: process.stdout.columns || 80,
    idle: idleFrom(process.cwd()),
  });
  process.stdout.write(`${ESC}?25l`); // the real CLI hides the cursor
  for (const step of steps) {
    await sleep(step.ms);
    process.stdout.write(step.out);
  }
  // Wait for input like the interactive CLI.
  process.stdin.resume();
}
