import { describe, expect, it } from "vitest";
import {
  checkPrompt,
  codePrompt,
  prPrompt,
  reviewPrompt,
  snippetPrompt,
} from "./prompt";

const at = (lines: number[]) => ({
  repo: "tznc/treq",
  ref: "main",
  path: "src/a.rs",
  lines: lines.map((line) => ({ line, text: `code ${line}` })),
});

describe("codePrompt", () => {
  it("leads with the file, line and code", () => {
    expect(codePrompt(at([4]), "why?")).toBe(
      "src/a.rs:4 (tznc/treq@main)\n```\n4  code 4\n```\n\nwhy?",
    );
  });

  it("numbers each line of a range", () => {
    expect(codePrompt(at([9, 10]), "x")).toBe(
      "src/a.rs:9-10 (tznc/treq@main)\n```\n 9  code 9\n10  code 10\n```\n\nx",
    );
  });

  it("embeds at most 10 lines, eliding the middle", () => {
    const prompt = codePrompt(at([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]), "x");
    expect(prompt.split("\n").slice(0, 14)).toEqual([
      "src/a.rs:1-12 (tznc/treq@main)",
      "```",
      " 1  code 1",
      " 2  code 2",
      " 3  code 3",
      " 4  code 4",
      " 5  code 5",
      "…",
      " 8  code 8",
      " 9  code 9",
      "10  code 10",
      "11  code 11",
      "12  code 12",
      "```",
    ]);
  });
});

describe("reviewPrompt", () => {
  const thread = {
    repo: "tznc/treq",
    pr: 7,
    path: "src/a.rs",
    lines: [
      { line: 3, text: " let a = 1;" },
      { line: 4, text: "+let b = 2;" },
    ],
    comments: [
      { author: "ana", body: "Name this better.\nMaybe `count`?" },
      { author: "bo", body: "Agreed." },
    ],
  };

  it("quotes the thread under the commented line and its context", () => {
    expect(reviewPrompt(thread, "")).toBe(
      "Address this review comment on tznc/treq#7.\n\nsrc/a.rs:4\n```\n3   let a = 1;\n4  +let b = 2;\n```\n\n> ana: Name this better.\n> Maybe `count`?\n>\n> bo: Agreed.",
    );
  });

  it("adds what the user typed", () => {
    expect(
      reviewPrompt(thread, "Use count.").endsWith(
        "> bo: Agreed.\n\nUse count.",
      ),
    ).toBe(true);
  });
});

describe("checkPrompt", () => {
  it("names the job, links it and says how to read its log", () => {
    const check = {
      repo: "tznc/treq",
      branch: "claude/x",
      job: "verify / ubuntu",
      url: "https://github.com/tznc/treq/actions/runs/5/job/9",
      runId: "5",
    };
    expect(checkPrompt(check, "")).toBe(
      'Fix the failing check "verify / ubuntu" in tznc/treq on claude/x.\nhttps://github.com/tznc/treq/actions/runs/5/job/9\nRead its log with `gh run view 5 --log-failed`.',
    );
    expect(checkPrompt({ ...check, branch: null }, "Only the lint.")).toBe(
      'Fix the failing check "verify / ubuntu" in tznc/treq.\nhttps://github.com/tznc/treq/actions/runs/5/job/9\nRead its log with `gh run view 5 --log-failed`.\n\nOnly the lint.',
    );
  });
});

describe("prPrompt", () => {
  it("leads with the pull request, then its description, cut at 2000 characters", () => {
    const pr = {
      repo: "tznc/treq",
      number: 7,
      title: "Fix it",
      url: "https://github.com/tznc/treq/pull/7",
      body: "Because.",
    };
    expect(prPrompt(pr, "Review it.")).toBe(
      "Pull request tznc/treq#7: Fix it\nhttps://github.com/tznc/treq/pull/7\n\nBecause.\n\nReview it.",
    );
    expect(prPrompt({ ...pr, body: "" }, "x")).toBe(
      "Pull request tznc/treq#7: Fix it\nhttps://github.com/tznc/treq/pull/7\n\nx",
    );
    expect(prPrompt({ ...pr, body: "y".repeat(2500) }, "x")).toContain(
      `${"y".repeat(2000)}…\n\nx`,
    );
  });
});

describe("snippetPrompt", () => {
  it("fences the code under where it is from, at most 10 lines", () => {
    expect(
      snippetPrompt({ source: "tznc/treq README", code: "a\nb\n" }, "run it"),
    ).toBe("From tznc/treq README:\n```\na\nb\n```\n\nrun it");
    const long = Array.from({ length: 12 }, (_, i) => `l${i + 1}`).join("\n");
    expect(snippetPrompt({ source: "s", code: long }, "x")).toContain(
      "l5\n…\nl8",
    );
  });
});
