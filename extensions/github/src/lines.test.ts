import { beforeEach, describe, expect, it } from "vitest";
import {
  blobContext,
  blobFile,
  blobLine,
  codeSource,
  diffContext,
  diffRef,
  prHeadRef,
  readThread,
} from "./lines";

beforeEach(() => {
  document.body.innerHTML = "";
});

describe("diffContext", () => {
  const row = (
    id: string,
    left: string,
    right: string,
    code: string,
    selected = false,
  ) =>
    `<tr id="${id}"><td ${left ? `data-line-number="${left}"` : ""} class="${selected ? "selected-line" : ""}"></td>
      <td ${right ? `data-line-number="${right}"` : ""}></td>
      <td class="blob-code"><span class="blob-code-inner" data-code-marker="${left && right ? " " : left ? "-" : "+"}">${code}</span></td></tr>`;
  const diff = (rows: string) =>
    `<div data-tagsearch-path="src/a.rs"><table><tbody>${rows}</tbody></table></div>`;

  it("takes the hovered row's new-side line and code", () => {
    document.body.innerHTML = diff(row("a", "9", "10", "let x = 1;"));
    expect(diffContext(document.querySelector("#a .blob-code")!)).toEqual({
      path: "src/a.rs",
      lines: [{ line: 10, text: " let x = 1;" }],
    });
  });

  it("takes the old side of a deleted line, marking each line as the diff does", () => {
    document.body.innerHTML = diff(row("a", "11", "", "gone"));
    expect(diffContext(document.querySelector("#a")!)?.lines).toEqual([
      { line: 11, text: "-gone" },
    ]);
  });

  it("takes every selected row when the hovered one is selected", () => {
    document.body.innerHTML = diff(
      row("a", "1", "1", "a", true) +
        row("b", "2", "", "b", true) +
        row("c", "", "2", "c", true) +
        row("d", "3", "3", "d"),
    );
    expect(
      diffContext(document.querySelector("#b")!)?.lines.map((l) => l.text),
    ).toEqual([" a", "-b", "+c"]);
    expect(
      diffContext(document.querySelector("#d")!)?.lines.map((l) => l.text),
    ).toEqual([" d"]);
  });

  it("ignores anything outside a diff", () => {
    document.body.innerHTML = `<p id="p">hi</p>`;
    expect(diffContext(document.querySelector("#p")!)).toBeNull();
  });
});

describe("blobContext", () => {
  beforeEach(() => {
    document.body.innerHTML = `<textarea id="read-only-cursor-text-area">one\ntwo\nthree\nfour</textarea>`;
  });

  it("takes the hovered line", () => {
    expect(blobContext(document, 2, "")).toEqual([{ line: 2, text: "two" }]);
  });

  it("takes the selected lines when the hovered one is among them", () => {
    expect(blobContext(document, 3, "#L2-L4").map((l) => l.line)).toEqual([
      2, 3, 4,
    ]);
    expect(blobContext(document, 1, "#L2-L4").map((l) => l.line)).toEqual([1]);
    expect(blobContext(document, 2, "#L2").map((l) => l.line)).toEqual([2]);
  });

  it("reads drawn lines without the file text", () => {
    document.body.innerHTML = `<div id="LC7">seven</div>`;
    expect(blobContext(document, 7, "")).toEqual([{ line: 7, text: "seven" }]);
  });
});

describe("blobLine", () => {
  it("finds the line number drawn at a height", () => {
    document.body.innerHTML = `<div class="react-code-file-contents">
      <div class="react-line-number" data-line-number="1"></div>
      <div class="react-line-number" data-line-number="2"></div></div>`;
    document
      .querySelectorAll<HTMLElement>(".react-line-number")
      .forEach((el, i) => {
        el.getBoundingClientRect = () =>
          ({ top: i * 20, bottom: i * 20 + 20 }) as DOMRect;
      });
    expect(blobLine(document, 25)?.dataset.lineNumber).toBe("2");
    expect(blobLine(document, 99)).toBeNull();
  });
});

describe("blobFile", () => {
  it("splits a slashed branch from the path with GitHub's page data", () => {
    document.body.innerHTML = `<script type="application/json" data-target="react-app.embeddedData">
      {"payload":{"codeViewLayoutRoute":{"path":"src/a.rs","refInfo":{"name":"claude/x"}}}}</script>`;
    expect(blobFile(document, "/tznc/treq/blob/claude/x/src/a.rs")).toEqual({
      ref: "claude/x",
      path: "src/a.rs",
    });
  });

  it("reads the first segment as the ref without page data for this file", () => {
    expect(blobFile(document, "/tznc/treq/blob/main/src/a.rs")).toEqual({
      ref: "main",
      path: "src/a.rs",
    });
    expect(blobFile(document, "/tznc/treq/tree/main")).toBeNull();
  });
});

describe("prHeadRef", () => {
  it("reads the head branch from a pull request's header", () => {
    document.body.innerHTML = `<span class="commit-ref css-truncate">main</span>
      <span class="commit-ref css-truncate"> claude/x </span>`;
    expect(prHeadRef(document)).toBe("claude/x");
  });
});

describe("diffContext on React diffs (commits, the new Files changed)", () => {
  const row = (
    old: string,
    now: string,
    marker: string,
    code: string,
    selected = false,
  ) =>
    `<tr class="diff-line-row" data-row-selected="${selected}">
      <td class="diff-line-number"><code>${old}</code></td><td class="diff-line-number"><code>${now}</code></td>
      <td class="diff-text-cell"><code class="diff-text"><span class="diff-text-marker">${marker}</span><div class="diff-text-inner">${code}</div></code></td></tr>`;
  const table = (rows: string) =>
    `<table aria-label="Diff for: src/b.ts"><tbody>${rows}</tbody></table>`;

  it("reads the hovered row's file, line, marker and code", () => {
    document.body.innerHTML = table(
      row("1", "1", " ", "a") + row("", "2", "+", "b"),
    );
    const added = document.querySelectorAll(".diff-text-inner")[1];
    expect(diffContext(added)).toEqual({
      path: "src/b.ts",
      lines: [{ line: 2, text: "+b" }],
    });
  });

  it("takes the selected rows when the hovered one is selected", () => {
    document.body.innerHTML = table(
      row("1", "1", " ", "a", true) +
        row("2", "", "-", "b", true) +
        row("3", "2", " ", "c"),
    );
    const [first, , last] = document.querySelectorAll(".diff-text-inner");
    expect(diffContext(first)?.lines.map((l) => l.text)).toEqual([" a", "-b"]);
    expect(diffContext(last)?.lines.map((l) => l.text)).toEqual([" c"]);
  });
});

describe("diffRef", () => {
  it("reads the ref a pull request, commit or comparison shows", () => {
    document.body.innerHTML = `<span class="commit-ref css-truncate">main</span><span class="commit-ref css-truncate">feat/x</span>`;
    expect(diffRef(document, "/tznc/treq/pull/7/files")).toBe("feat/x");
    expect(diffRef(document, "/tznc/treq/commit/abc123")).toBe("abc123");
    expect(diffRef(document, "/tznc/treq/compare/main...claude/x")).toBe(
      "claude/x",
    );
    expect(diffRef(document, "/tznc/treq/compare/main...fork:feat%2Fy")).toBe(
      "feat/y",
    );
    expect(diffRef(document, "/tznc/treq/issues/3")).toBeNull();
  });
});

describe("readThread", () => {
  const fragment = () =>
    new DOMParser().parseFromString(
      `<table><tr><td data-line-number="3"></td><td><span class="blob-code-inner" data-code-marker=" ">let a;</span></td></tr>
       <tr><td data-line-number="4"></td><td><span class="blob-code-inner" data-code-marker="+">let b;</span></td></tr></table>
       <div class="review-comment"><a class="author">ana</a><div class="comment-body"> Rename b. </div></div>
       <div class="review-comment"><a class="author">bo</a><div class="comment-body">Agreed.</div></div>`,
      "text/html",
    );

  it("reads the file, the lines it shows and each comment", () => {
    document.body.innerHTML = `<div class="review-thread-component"><a class="text-mono">src/a.rs</a></div>`;
    const thread = document.querySelector(".review-thread-component")!;
    expect(readThread(thread, fragment())).toEqual({
      path: "src/a.rs",
      lines: [
        { line: 3, text: " let a;" },
        { line: 4, text: "+let b;" },
      ],
      comments: [
        { author: "ana", body: "Rename b." },
        { author: "bo", body: "Agreed." },
      ],
    });
  });

  it("takes the file from the diff holding it on the Files tab", () => {
    document.body.innerHTML = `<div data-tagsearch-path="src/c.rs"><div class="review-thread-component"></div></div>`;
    expect(
      readThread(
        document.querySelector(".review-thread-component")!,
        fragment(),
      ).path,
    ).toBe("src/c.rs");
  });
});

describe("codeSource", () => {
  it("names where a code block is", () => {
    expect(codeSource("tznc/treq", "/tznc/treq/issues/12")).toBe(
      "tznc/treq#12",
    );
    expect(codeSource("tznc/treq", "/tznc/treq/pull/7/files")).toBe(
      "tznc/treq#7",
    );
    expect(codeSource("tznc/treq", "/tznc/treq/blob/main/docs/a.md")).toBe(
      "tznc/treq docs/a.md",
    );
    expect(codeSource("tznc/treq", "/tznc/treq")).toBe("tznc/treq README");
  });
});

describe("readThread comment text", () => {
  it("keeps paragraphs and shows a suggested change as code", () => {
    const content = new DOMParser().parseFromString(
      `<div class="review-comment"><a class="author">ana</a><div class="comment-body">
        <p>Too long.</p>   <p>Shorter:</p>
        <div class="js-suggested-changes-blob"><div>   Suggested change   </div><table>
          <tr><td class="blob-num">·</td><td class="blob-code-inner blob-code-deletion">old line</td></tr>
          <tr><td class="blob-num">·</td><td class="blob-code-inner blob-code-addition">new line</td></tr>
        </table></div></div></div>`,
      "text/html",
    );
    document.body.innerHTML = `<div class="review-thread-component"><a class="text-mono">a.md</a></div>`;
    const { comments } = readThread(
      document.querySelector(".review-thread-component")!,
      content,
    );
    expect(comments[0].body).toBe(
      "Too long.\nShorter:\nSuggested change:\n```\nnew line\n```",
    );
  });
});
