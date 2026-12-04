import {
  Composer,
  codeTarget,
  type Memory,
  openUrl,
  type Target,
} from "./composer";
import {
  codeBlockTarget,
  decorateFailedJob,
  decorateThreads,
  prTarget,
} from "./entries";
import {
  blobContext,
  blobFile,
  blobLine,
  diffContext,
  diffRef,
  prHeadRef,
} from "./lines";
import { currentPage } from "./page";
import { loadSettings, providers, type Store } from "./settings";
import { renderOpenIn } from "./sidebar";

// The last agent sent to, and unsent drafts, outlive the page.
const local: Memory = {
  get: async (key) =>
    (await chrome.storage.local.get(key))[key] as string | undefined,
  set: async (key, value) => {
    if (value === null) await chrome.storage.local.remove(key);
    else await chrome.storage.local.set({ [key]: value });
  },
};
const composer = new Composer(document, openUrl, ["treq"], local);

/** A review thread's deferred comments, as GitHub renders them. */
const loadHtml = async (url: string) =>
  new DOMParser().parseFromString(
    await (await fetch(url, { headers: { Accept: "text/html" } })).text(),
    "text/html",
  );

/** A workflow run's branch, from GitHub's API; null when it cannot say (private repositories). */
const runBranch = (repo: string) => async (runId: string) => {
  const res = await fetch(
    `https://api.github.com/repos/${repo}/actions/runs/${runId}`,
  );
  return res.ok ? ((await res.json()).head_branch ?? null) : null;
};

/** "Ask about this PR", after the Open in links. */
function renderAsk(repo: string, number: number): void {
  const links = document.getElementById("treq-open-in");
  if (!links || links.querySelector(".treq-ask")) return;
  const ask = document.createElement("button");
  ask.type = "button";
  ask.className = "treq-open-in__link treq-ask";
  ask.textContent = "Ask about this PR";
  ask.addEventListener("click", () =>
    composer.open(
      null,
      prTarget(document, repo, number, prHeadRef(document)),
      ask.getBoundingClientRect(),
    ),
  );
  links.append(ask);
}

// GitHub navigates without reloading and re-renders often: redraw on any
// DOM change, at most once a frame. Each render is idempotent.
let queued = false;
function render(): void {
  queued = false;
  const page = currentPage(document, location.pathname);
  renderOpenIn(document, page ?? { kind: "other", repo: "" });
  if (!page) return;
  if (page.kind === "pr") {
    renderAsk(page.repo, page.number);
    const pr = {
      repo: page.repo,
      pr: page.number,
      branch: prHeadRef(document),
    };
    decorateThreads(document, pr, composer, loadHtml);
  }
  decorateFailedJob(
    document,
    location.pathname,
    page.repo,
    composer,
    runBranch(page.repo),
  );
}

new MutationObserver(() => {
  if (!queued) {
    queued = true;
    requestAnimationFrame(render);
  }
}).observe(document.documentElement, { childList: true, subtree: true });
render();

/** What is under the pointer to prompt about (code lines, or a code block), and where it is drawn. */
function targetUnder(
  target: Element,
  x: number,
  y: number,
): [Target, DOMRect] | [null, null] {
  const page = currentPage(document, location.pathname);
  if (!page) return [null, null];
  const diff = diffContext(target);
  const ref = diff && diffRef(document, location.pathname);
  const row = target.closest("tr");
  if (diff && ref && row)
    return [
      codeTarget({ repo: page.repo, ref, ...diff }),
      row.getBoundingClientRect(),
    ];

  const pre = target.closest(".markdown-body pre");
  if (pre) {
    const branch = page.kind === "pr" ? prHeadRef(document) : null;
    const box = pre.getBoundingClientRect();
    // Left of GitHub's own copy button, at the block's top right.
    return [
      codeBlockTarget(pre, page.repo, location.pathname, branch),
      new DOMRect(box.left, box.top + 4, box.width - 44, 0),
    ];
  }

  // Blob code is drawn under a textarea outside the code element: go by position.
  const box = document
    .querySelector(".react-code-file-contents")
    ?.getBoundingClientRect();
  const inside =
    box && x >= box.left && x < box.right && y >= box.top && y < box.bottom;
  const file = inside && blobFile(document, location.pathname);
  const number = file && blobLine(document, y);
  if (!box || !file || !number) return [null, null];
  const line = number.getBoundingClientRect();
  const lines = blobContext(
    document,
    Number(number.dataset.lineNumber),
    location.hash,
  );
  return [
    codeTarget({ repo: page.repo, ...file, lines }),
    new DOMRect(box.left, line.top, box.width, line.height),
  ];
}

let pointer: MouseEvent | null = null;
document.addEventListener(
  "mousemove",
  (event) => {
    if (!pointer)
      requestAnimationFrame(() => {
        const e = pointer;
        pointer = null;
        if (
          !e ||
          !(e.target instanceof Element) ||
          composer.root.contains(e.target)
        )
          return;
        composer.hover(...targetUnder(e.target, e.clientX, e.clientY));
      });
    pointer = event;
  },
  { passive: true },
);

// Which agents the buttons offer, from the options page.
const store = chrome.storage.sync as Store;
const applySettings = () =>
  loadSettings(store).then((settings) => {
    composer.providers = providers(settings);
    // Buttons already in the page show the old agents: draw them again.
    for (const bar of document.querySelectorAll(".treq-icons--inline"))
      bar.remove();
    for (const el of document.querySelectorAll<HTMLElement>("[data-treq]")) {
      delete el.dataset.treq;
    }
    render();
  });
applySettings();
chrome.storage.onChanged.addListener(
  (_, area) => area === "sync" && applySettings(),
);
