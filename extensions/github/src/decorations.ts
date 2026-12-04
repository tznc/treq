import type { Composer, Target } from "./composer";
import { prHeadRef, readThread } from "./lines";
import { checkPrompt, reviewPrompt } from "./prompt";
import { OPEN_IN_ID } from "./sidebar";
import { prTarget } from "./targets";

/** Marks an element the extension already decorated (`data-treq`). */
const MARK = "treq";
/** The icon bars the decorations place in the page. */
const PLACED = ".treq-icons--inline";

/**
 * Adds agent buttons to each review thread's header (the Conversation and
 * Files tabs alike): they ask to address the thread. GitHub defers the
 * comments of collapsed threads, so they are fetched (`load`) up front.
 */
export function decorateThreads(
  doc: Document,
  pr: { repo: string; pr: number; branch: string | null },
  composer: Composer,
  load: (url: string) => Promise<ParentNode>,
): void {
  for (const thread of doc.querySelectorAll<HTMLElement>(
    `.review-thread-component:not([data-${MARK}])`,
  )) {
    thread.dataset[MARK] = "";
    const header = thread.firstElementChild;
    if (!header) continue;
    const data = readThread(thread);
    const url = thread.dataset.deferredContentUrl;
    if (!data.comments.length && url) {
      load(url)
        .then((content) => Object.assign(data, readThread(thread, content)))
        .catch(() => {});
    }
    header.append(
      composer.icons({
        repo: pr.repo,
        branch: pr.branch,
        label: `review on ${data.path || "this pull request"}`,
        key: `thread:${url ?? data.path}`,
        optional: true,
        prompt: (text) =>
          reviewPrompt({ repo: pr.repo, pr: pr.pr, ...data }, text),
      }),
    );
  }
}

/**
 * On a failed GitHub Actions job's page, adds agent buttons beside its name
 * that ask to fix it. `branchOf` finds the run's branch (the API), else
 * the agent starts in the home repository.
 */
export function decorateFailedJob(
  doc: Document,
  pathname: string,
  repo: string,
  composer: Composer,
  branchOf: (runId: string) => Promise<string | null>,
): void {
  const m = /^\/[^/]+\/[^/]+\/actions\/runs\/(\d+)\/job\/(\d+)/.exec(pathname);
  if (!m) return;
  // The job's name heads its log; the line under it says how it ended.
  const title = doc.querySelector<HTMLElement>("#check-step-header-title");
  const header = title?.closest(".CheckRun-header");
  const ended = title?.closest(".CheckRun-log-title")?.textContent ?? "";
  if (!title || !header || MARK in title.dataset) return;
  if (!/\bfailed\b/.test(ended)) return;
  title.dataset[MARK] = "";
  const [path, runId, jobId] = m;
  const check = {
    repo,
    branch: null as string | null,
    job: title.textContent?.trim() ?? "",
    url: `https://github.com${path}`,
    runId,
  };
  const target: Target = {
    repo,
    branch: null,
    label: `check ${check.job}`,
    key: `check:${jobId}`,
    optional: true,
    prompt: (text) => checkPrompt(check, text),
  };
  branchOf(runId)
    .then((branch) => {
      check.branch = branch;
      target.branch = branch;
    })
    .catch(() => {});
  header.append(composer.icons(target));
}

/** Adds "Ask about this PR" after the Open in links, once they are drawn. */
export function decorateAsk(
  doc: Document,
  composer: Composer,
  repo: string,
  number: number,
): void {
  const links = doc.getElementById(OPEN_IN_ID);
  if (!links || links.querySelector(".treq-ask")) return;
  const ask = doc.createElement("button");
  ask.type = "button";
  ask.className = "treq-open-in__link treq-ask";
  ask.textContent = "Ask about this PR";
  ask.addEventListener("click", () =>
    composer.open(
      null,
      prTarget(doc, repo, number, prHeadRef(doc)),
      ask.getBoundingClientRect(),
    ),
  );
  links.append(ask);
}

/** Removes the buttons placed in the page, so the next render draws them again. */
export function resetDecorations(doc: Document): void {
  for (const bar of doc.querySelectorAll(PLACED)) bar.remove();
  for (const el of doc.querySelectorAll<HTMLElement>(`[data-${MARK}]`)) {
    delete el.dataset[MARK];
  }
}
