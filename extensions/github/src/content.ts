import { Composer, type Memory, openUrl } from "./composer";
import {
  decorateAsk,
  decorateFailedJob,
  decorateThreads,
  resetDecorations,
} from "./decorations";
import { prHeadRef } from "./lines";
import { currentPage } from "./page";
import { loadSettings, providers, type Store } from "./settings";
import { renderOpenIn } from "./sidebar";
import { targetAt } from "./targets";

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

// GitHub navigates without reloading and re-renders often: redraw on any
// DOM change, at most once a frame. Each render is idempotent.
let queued = false;
function render(): void {
  queued = false;
  const page = currentPage(document, location.pathname);
  renderOpenIn(document, page);
  if (!page) return;
  if (page.kind === "pr") {
    decorateAsk(document, composer, page.repo, page.number);
    const pr = {
      repo: page.repo,
      pr: page.number,
      branch: prHeadRef(document),
    };
    decorateThreads(document, pr, composer, loadHtml);
  }
  const branchOf = runBranch(page.repo);
  decorateFailedJob(document, location.pathname, page.repo, composer, branchOf);
}

new MutationObserver(() => {
  if (!queued) {
    queued = true;
    requestAnimationFrame(render);
  }
}).observe(document.documentElement, { childList: true, subtree: true });
render();

// Buttons beside what is under the pointer, at most once a frame.
let pointer: MouseEvent | null = null;
document.addEventListener(
  "mousemove",
  (event) => {
    if (!pointer) requestAnimationFrame(hover);
    pointer = event;
  },
  { passive: true },
);
function hover(): void {
  const e = pointer;
  pointer = null;
  const page = currentPage(document, location.pathname);
  if (!e || !(e.target instanceof Element) || composer.root.contains(e.target))
    return;
  composer.hover(
    ...(page
      ? targetAt(document, page, location, e.target, e.clientX, e.clientY)
      : [null, null]),
  );
}

// Which agents the buttons offer, from the options page; buttons already
// in the page are drawn again with them.
const store = chrome.storage.sync as Store;
const applySettings = () =>
  loadSettings(store).then((settings) => {
    composer.providers = providers(settings);
    resetDecorations(document);
    render();
  });
applySettings();
chrome.storage.onChanged.addListener(
  (_, area) => area === "sync" && applySettings(),
);
