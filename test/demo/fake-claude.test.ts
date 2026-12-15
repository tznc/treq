import { describe, expect, it } from "vitest";
import {
  DEFAULT_PROMPT,
  promptFrom,
  session,
} from "../../e2e/desktop/landing/fake-claude.ts";

// biome-ignore lint/suspicious/noControlCharactersInRegex: strips ANSI escapes.
const plain = (s: string) => s.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "");
const output = (cols: number, prompt = DEFAULT_PROMPT) =>
  session({ prompt, cwd: "/home/demo/event-bus", cols })
    .map((s) => s.out)
    .join("");
/** What the terminal shows: each line after its last carriage return. */
const screen = (cols: number) =>
  plain(output(cols))
    .split("\n")
    .map((line) => line.slice(line.lastIndexOf("\r") + 1));

describe("fake claude", () => {
  it("takes the prompt treq appends after its flags", () => {
    expect(
      promptFrom([
        "--permission-mode",
        "acceptEdits",
        "--append-system-prompt-file",
        "/tmp/p.txt",
        "Fix it",
      ]),
    ).toBe("Fix it");
    expect(
      promptFrom([
        "--permission-mode",
        "acceptEdits",
        "--append-system-prompt-file",
        "/tmp/p.txt",
      ]),
    ).toBeUndefined();
    expect(promptFrom([])).toBeUndefined();
  });

  it("opens with the orange mascot beside the version, model and cwd, as the real CLI does", () => {
    const out = output(80);
    const lines = screen(80);
    const mascot = [" ▐▛███▜▌", "▝▜█████▛▘", "  ▘▘ ▝▝"];
    for (const [i, art] of mascot.entries()) {
      expect(lines[i]?.startsWith(art), lines[i]).toBe(true);
    }
    expect(lines[0]).toContain("Claude Code v");
    expect(lines[2]).toContain("/home/demo/event-bus");
    expect(out).toContain("\x1b[38;2;215;119;87m ▐▛███▜▌");
  });

  it("plays a Claude Code session: banner, prompt, tool calls, then an idle input box", () => {
    const lines = screen(80);
    const at = (text: string) => lines.findIndex((l) => l.includes(text));
    const order = [
      "Claude Code v",
      `> ${DEFAULT_PROMPT}`,
      "⏺ Read(packages/web/src/lib/client.ts)",
      "⏺ Update(packages/web/src/lib/client.ts)",
      "⏺ Bash(npm test -- client)",
      "? for shortcuts",
    ].map(at);
    expect(order.every((i) => i >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it("animates a spinner and clears it before the next line", () => {
    const steps = session({ prompt: DEFAULT_PROMPT, cwd: "/r", cols: 80 });
    expect(
      steps.filter((s) => s.out.includes("esc to interrupt")).length,
    ).toBeGreaterThan(5);
    expect(screen(80).some((l) => l.includes("esc to interrupt"))).toBe(false);
  });

  it("streams in a few seconds, so the recorded clip can hold the result", () => {
    const ms = session({ prompt: DEFAULT_PROMPT, cwd: "/r", cols: 80 }).reduce(
      (t, s) => t + s.ms,
      0,
    );
    expect(ms).toBeGreaterThan(3000);
    expect(ms).toBeLessThan(7000);
  });

  it("fits a narrow pane", () => {
    for (const cols of [60, 72, 100]) {
      for (const line of screen(cols))
        expect([...line].length, line).toBeLessThanOrEqual(cols);
    }
  });
});
