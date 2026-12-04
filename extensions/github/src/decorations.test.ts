import { beforeEach, describe, expect, it, vi } from "vitest";
import { Composer } from "./composer";
import {
  decorateAsk,
  decorateFailedJob,
  decorateThreads,
  resetDecorations,
} from "./decorations";
import { OPEN_IN_ID } from "./sidebar";
import { $ } from "./testing";

const settle = () => new Promise((r) => setTimeout(r, 0));
let open: ReturnType<typeof vi.fn>;
let composer: Composer;
beforeEach(() => {
  document.body.innerHTML = "";
  document.title = "";
  open = vi.fn();
  composer = new Composer(document, open, ["treq"]);
});
const sendEmpty = () => $(".treq-composer__send").click();
const sent = () => decodeURIComponent(open.mock.calls[0][0]);

describe("decorateThreads", () => {
  const fragment = `<table><tr><td data-line-number="4"></td><td><span class="blob-code-inner" data-code-marker="+">let b;</span></td></tr></table>
    <div class="review-comment"><a class="author">ana</a><div class="comment-body">Rename b.</div></div>`;
  const pr = { repo: "tznc/treq", pr: 7, branch: "feat/x" };

  it("adds icon buttons to each thread's header, fetching deferred comments", async () => {
    document.body.innerHTML = `<div class="review-thread-component" data-deferred-content-url="/t/1">
      <div class="header"><a class="text-mono">src/a.rs</a></div></div>`;
    const load = vi.fn(async () =>
      new DOMParser().parseFromString(fragment, "text/html"),
    );
    decorateThreads(document, pr, composer, load);
    decorateThreads(document, pr, composer, load);
    expect(
      document.querySelectorAll(".header .treq-icons--inline"),
    ).toHaveLength(1);
    expect(load).toHaveBeenCalledExactlyOnceWith("/t/1");
    await settle();
    $(".header .treq-line__icon").click();
    await settle();
    sendEmpty();
    expect(sent()).toBe(
      "treq://agent/start?repo=tznc/treq&branch=feat/x&prompt=Address this review comment on tznc/treq#7.\n\nsrc/a.rs:4\n```\n4  +let b;\n```\n\n> ana: Rename b.",
    );
  });

  it("reads comments already on the page without fetching", async () => {
    document.body.innerHTML = `<div class="review-thread-component"><div class="header"><a class="text-mono">src/a.rs</a></div>${fragment}</div>`;
    const load = vi.fn();
    decorateThreads(document, { ...pr, branch: null }, composer, load);
    expect(load).not.toHaveBeenCalled();
    $(".header .treq-line__icon").click();
    await settle();
    sendEmpty();
    expect(sent()).toContain("> ana: Rename b.");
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
    expect(
      document.querySelectorAll(".CheckRun-header > .treq-icons--inline"),
    ).toHaveLength(1);
    expect(branchOf).toHaveBeenCalledExactlyOnceWith("5");
    await settle();
    $(".treq-line__icon").click();
    await settle();
    sendEmpty();
    expect(sent()).toBe(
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

describe("decorateAsk", () => {
  it("adds Ask about this PR after the Open in links, once", async () => {
    document.title = "Fix login by ana · Pull Request #7 · tznc/treq · GitHub";
    document.body.innerHTML = `<div id="${OPEN_IN_ID}"></div><span class="commit-ref css-truncate">main</span><span class="commit-ref css-truncate">feat/x</span>`;
    decorateAsk(document, composer, "tznc/treq", 7);
    decorateAsk(document, composer, "tznc/treq", 7);
    expect(document.querySelectorAll(`#${OPEN_IN_ID} .treq-ask`)).toHaveLength(
      1,
    );
    $(".treq-ask").click();
    await settle();
    expect($(".treq-composer__context").textContent).toBe("tznc/treq#7");
  });

  it("waits for the links", () => {
    decorateAsk(document, composer, "tznc/treq", 7);
    expect(document.querySelector(".treq-ask")).toBeNull();
  });
});

describe("resetDecorations", () => {
  it("removes placed buttons so the next render draws them again", () => {
    document.body.innerHTML = `<div class="review-thread-component"><div class="header"><a class="text-mono">a</a></div></div>`;
    decorateThreads(
      document,
      { repo: "tznc/treq", pr: 7, branch: null },
      composer,
      vi.fn(),
    );
    resetDecorations(document);
    expect(document.querySelector(".treq-icons--inline")).toBeNull();
    decorateThreads(
      document,
      { repo: "tznc/treq", pr: 7, branch: null },
      composer,
      vi.fn(),
    );
    expect(document.querySelectorAll(".treq-icons--inline")).toHaveLength(1);
  });
});
