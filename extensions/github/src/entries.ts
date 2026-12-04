import type { Composer, Target } from "./composer";
import { codeSource, readThread } from "./lines";
import { checkPrompt, prPrompt, reviewPrompt, snippetPrompt } from "./prompt";

/** Marks an element the extension already decorated. */
const MARK = "treq";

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
    const target: Target = {
      repo: pr.repo,
      branch: pr.branch,
      label: `review on ${data.path || "this pull request"}`,
      key: `thread:${url ?? data.path}`,
      optional: true,
      prompt: (text) =>
        reviewPrompt({ repo: pr.repo, pr: pr.pr, ...data }, text),
    };
    header.append(composer.icons(target));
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
  // The job's name heads its log; the line under it says how it ended.
  const title = doc.querySelector<HTMLElement>("#check-step-header-title");
  const header = title?.closest(".CheckRun-header");
  if (!m || !title || !header || title.dataset[MARK] !== undefined) return;
  if (
    !/\bfailed\b/.test(title.closest(".CheckRun-log-title")?.textContent ?? "")
  )
    return;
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

/** Asks about pull request `number`: its title and description lead the prompt. */
export function prTarget(
  doc: Document,
  repo: string,
  number: number,
  branch: string | null,
): Target {
  const title =
    /^(.*) by \S+ · Pull Request #\d+/.exec(doc.title)?.[1] ?? `#${number}`;
  const body = doc.querySelector(".js-comment-body")?.textContent?.trim() ?? "";
  const pr = {
    repo,
    number,
    title,
    url: `https://github.com/${repo}/pull/${number}`,
    body,
  };
  return {
    repo,
    branch,
    label: `${repo}#${number}`,
    key: `pr:${repo}#${number}`,
    prompt: (text) => prPrompt(pr, text),
  };
}

/** Asks about a Markdown code block (a README, an issue or a comment). */
export function codeBlockTarget(
  pre: Element,
  repo: string,
  pathname: string,
  branch: string | null,
): Target {
  const source = codeSource(repo, pathname);
  const code = pre.textContent ?? "";
  return {
    repo,
    branch,
    label: `code in ${source}`,
    key: `code:${source}:${code.slice(0, 80)}`,
    prompt: (text) => snippetPrompt({ source, code }, text),
  };
}
