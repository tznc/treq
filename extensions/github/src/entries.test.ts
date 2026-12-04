import { beforeEach, describe, expect, it, vi } from "vitest";
import { Composer } from "./composer";
import {
  codeBlockTarget,
  decorateFailedJob,
  decorateThreads,
  prTarget,
} from "./entries";

const settle = () => new Promise((r) => setTimeout(r, 0));
let open: ReturnType<typeof vi.fn>;
let composer: Composer;
beforeEach(() => {
  document.body.innerHTML = "";
  document.title = "";
  open = vi.fn();
  composer = new Composer(document, open, ["treq"]);
});
const sendEmpty = () =>
  document.querySelector<HTMLButtonElement>(".treq-composer__send")!.click();

describe("decorateThreads", () => {
  const fragment = `<table><tr><td data-line-number="4"></td><td><span class="blob-code-inner" data-code-marker="+">let b;</span></td></tr></table>
    <div class="review-comment"><a class="author">ana</a><div class="comment-body">Rename b.</div></div>`;

  it("adds icon buttons to each thread's header, fetching deferred comments", async () => {
    document.body.innerHTML = `<div class="review-thread-component" data-deferred-content-url="/t/1">
      <div class="header"><a class="text-mono">src/a.rs</a></div></div>`;
    const load = vi.fn(async () =>
      new DOMParser().parseFromString(fragment, "text/html"),
    );
    const target = { repo: "tznc/treq", pr: 7, branch: "feat/x" };
    decorateThreads(document, target, composer, load);
    decorateThreads(document, target, composer, load);
    expect(
      document.querySelectorAll(".header .treq-icons--inline"),
    ).toHaveLength(1);
    expect(load).toHaveBeenCalledTimes(1);
    expect(load).toHaveBeenCalledWith("/t/1");
    await settle();
    document
      .querySelector<HTMLButtonElement>(".header .treq-line__icon")!
      .click();
    await settle();
    sendEmpty();
    expect(open).toHaveBeenCalledWith(
      `treq://agent/start?repo=tznc%2Ftreq&branch=feat%2Fx&prompt=${encodeURIComponent(
        "Address this review comment on tznc/treq#7.\n\nsrc/a.rs:4\n```\n4  +let b;\n```\n\n> ana: Rename b.",
      )}`,
    );
  });

  it("reads comments already on the page without fetching", async () => {
    document.body.innerHTML = `<div class="review-thread-component"><div class="header"><a class="text-mono">src/a.rs</a></div>${fragment}</div>`;
    const load = vi.fn();
    decorateThreads(
      document,
      { repo: "tznc/treq", pr: 7, branch: null },
      composer,
      load,
    );
    expect(load).not.toHaveBeenCalled();
    document
      .querySelector<HTMLButtonElement>(".header .treq-line__icon")!
      .click();
    await settle();
    sendEmpty();
    expect(decodeURIComponent(open.mock.calls[0][0])).toContain(
      "> ana: Rename b.",
    );
  });
});

describe("decorateFailedJob", () => {
  const page = (failed: boolean) =>
    `<div class="CheckRun-header"><span class="CheckRun-log-title">
       <div class="f4"><div><a id="check-step-header-title" href="#logs">verify / ubuntu</a></div></div>
       <span>${failed ? "failed" : "succeeded"} 3 minutes ago</span></span></div>`;
  const path = "/tznc/treq/actions/runs/5/job/9";

  it("offers to fix a failed job, on its run's branch", async () => {
    document.body.innerHTML = page(true);
    const branchOf = vi.fn(async () => "claude/x");
    decorateFailedJob(document, path, "tznc/treq", composer, branchOf);
    decorateFailedJob(document, path, "tznc/treq", composer, branchOf);
    expect(document.querySelectorAll(".treq-icons--inline")).toHaveLength(1);
    expect(
      document.querySelector(".CheckRun-header > .treq-icons--inline"),
    ).not.toBeNull();
    expect(branchOf).toHaveBeenCalledWith("5");
    await settle();
    document.querySelector<HTMLButtonElement>(".treq-line__icon")!.click();
    await settle();
    sendEmpty();
    expect(decodeURIComponent(open.mock.calls[0][0])).toBe(
      'treq://agent/start?repo=tznc/treq&branch=claude/x&prompt=Fix the failing check "verify / ubuntu" in tznc/treq on claude/x.\nhttps://github.com/tznc/treq/actions/runs/5/job/9\nRead its log with `gh run view 5 --log-failed`.',
    );
  });

  it("leaves passing jobs and other pages alone", () => {
    document.body.innerHTML = page(false);
    decorateFailedJob(document, path, "tznc/treq", composer, vi.fn());
    document.body.innerHTML = page(true);
    decorateFailedJob(
      document,
      "/tznc/treq/actions",
      "tznc/treq",
      composer,
      vi.fn(),
    );
    expect(document.querySelector(".treq-icons--inline")).toBeNull();
  });
});

describe("prTarget", () => {
  it("asks about the pull request with its title and description", () => {
    document.title = "Fix login by ana · Pull Request #7 · tznc/treq · GitHub";
    document.body.innerHTML = `<div class="comment-body js-comment-body">Because it broke.</div>`;
    const t = prTarget(document, "tznc/treq", 7, "feat/x");
    expect([t.label, t.branch, t.optional]).toEqual([
      "tznc/treq#7",
      "feat/x",
      undefined,
    ]);
    expect(t.prompt("Review it.")).toBe(
      "Pull request tznc/treq#7: Fix login\nhttps://github.com/tznc/treq/pull/7\n\nBecause it broke.\n\nReview it.",
    );
  });
});

describe("codeBlockTarget", () => {
  it("asks about a Markdown code block, naming where it is", () => {
    document.body.innerHTML = `<div class="markdown-body"><pre>make bump\n</pre></div>`;
    const t = codeBlockTarget(
      document.querySelector("pre")!,
      "tznc/treq",
      "/tznc/treq/issues/3",
      null,
    );
    expect(t.label).toBe("code in tznc/treq#3");
    expect(t.prompt("Why?")).toBe(
      "From tznc/treq#3:\n```\nmake bump\n```\n\nWhy?",
    );
  });
});
