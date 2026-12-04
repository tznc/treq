import type { CodeLine, Comment } from "./prompt";

/** A classic diff row's line (its new side, else its old) and marked code. */
const rowLine = (row: Element): CodeLine | null => {
  const numbers = [...row.querySelectorAll("td[data-line-number]")]
    .map((td) => td.getAttribute("data-line-number"))
    .filter((n) => n && /^\d+$/.test(n));
  const line = numbers[numbers.length - 1];
  const code = row.querySelector(".blob-code-inner");
  const text = `${code?.getAttribute("data-code-marker") ?? ""}${code?.textContent ?? ""}`;
  return line ? { line: Number(line), text: text.replace(/\n$/, "") } : null;
};

/** A React diff row's line (its new side, else its old) and marked code. */
const reactRowLine = (row: Element): CodeLine | null => {
  const numbers = [...row.querySelectorAll("td.diff-line-number code")]
    .map((c) => c.textContent?.trim() ?? "")
    .filter((n) => /^\d+$/.test(n));
  const cells = [...row.querySelectorAll(".diff-text")];
  const cell = cells.filter((c) => c.textContent?.trim()).pop() ?? cells[0];
  const marker = cell?.querySelector(".diff-text-marker")?.textContent || " ";
  const code = cell?.querySelector(".diff-text-inner")?.textContent ?? "";
  const line = numbers[numbers.length - 1];
  return line ? { line: Number(line), text: `${marker}${code}` } : null;
};

const present = (l: CodeLine | null): l is CodeLine => l !== null;

/**
 * The file and lines of the diff row holding `target` (each row's new side,
 * else its old, its code after its ` `, `+` or `-` marker): every selected
 * row when it is one of them, else its own. Reads GitHub's classic diffs
 * and its React ones (commit pages, the new Files changed).
 */
export function diffContext(
  target: Element,
): { path: string; lines: CodeLine[] } | null {
  const file = target.closest("[data-tagsearch-path]");
  const row = target.closest("tr");
  const path = file?.getAttribute("data-tagsearch-path");
  if (file && row && path && rowLine(row)) {
    const selected = [...file.querySelectorAll("tr")].filter((r) =>
      r.querySelector("td.selected-line"),
    );
    const rows = selected.includes(row) ? selected : [row];
    return { path, lines: rows.map(rowLine).filter(present) };
  }
  const reactRow = target.closest("tr.diff-line-row");
  const table = reactRow?.closest('table[aria-label^="Diff for: "]');
  if (!reactRow || !table || !reactRowLine(reactRow)) return null;
  const selected = [
    ...table.querySelectorAll('tr.diff-line-row[data-row-selected="true"]'),
  ];
  const rows = selected.includes(reactRow) ? selected : [reactRow];
  return {
    path: (table.getAttribute("aria-label") ?? "").slice("Diff for: ".length),
    lines: rows.map(reactRowLine).filter(present),
  };
}

/** The ref a pull request (its head), commit or comparison (its head) shows. */
export function diffRef(doc: Document, pathname: string): string | null {
  const [, , , kind, ...rest] = pathname.split("/");
  if (kind === "pull") return prHeadRef(doc);
  if (kind === "commit") return rest[0] || null;
  if (kind !== "compare") return null;
  const head =
    decodeURIComponent(rest.join("/"))
      .split(/\.{2,3}/)
      .pop() ?? "";
  return head.slice(head.indexOf(":") + 1) || null;
}

/**
 * A review thread's file, the diff lines it shows (ending at the commented
 * one) and its comments. `content` holds them when GitHub defers them.
 */
export function readThread(
  thread: Element,
  content: ParentNode = thread,
): { path: string; lines: CodeLine[]; comments: Comment[] } {
  const path =
    thread.querySelector("a.text-mono")?.textContent?.trim() ||
    thread
      .closest("[data-tagsearch-path]")
      ?.getAttribute("data-tagsearch-path") ||
    "";
  const lines = [...content.querySelectorAll("tr")]
    .map(rowLine)
    .filter(present);
  const comments = [...content.querySelectorAll(".comment-body")].map(
    (body) => ({
      author:
        body
          .closest(".review-comment, .timeline-comment, .js-comment")
          ?.querySelector(".author")
          ?.textContent?.trim() ?? "",
      body: commentText(body),
    }),
  );
  return { path, lines, comments };
}

/**
 * A comment's text: a line per paragraph, its suggested change (the lines
 * it adds) as code, and no blank lines.
 */
function commentText(body: Element): string {
  const copy = body.cloneNode(true) as Element;
  for (const blob of copy.querySelectorAll(".js-suggested-changes-blob")) {
    const added = [...blob.querySelectorAll(".blob-code-addition")]
      .map((c) => c.textContent?.trim() ?? "")
      .join("\n");
    blob.replaceWith(`\nSuggested change:\n\`\`\`\n${added}\n\`\`\`\n`);
  }
  for (const block of copy.querySelectorAll("p, li, pre, br, div")) {
    block.append("\n");
  }
  return (copy.textContent ?? "")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .join("\n");
}

/** Where a code block on `pathname` is, for a prompt about it. */
export function codeSource(repo: string, pathname: string): string {
  const [, , , kind, id, ...rest] = pathname.split("/");
  if ((kind === "issues" || kind === "pull") && id) return `${repo}#${id}`;
  if (kind === "blob" && rest.length) return `${repo} ${rest.join("/")}`;
  return `${repo} README`;
}

/**
 * Line `line` of the blob view, or the selected lines (`#L2-L4`) when it is
 * one of them. The view draws only lines on screen; its hidden textarea
 * holds the whole file.
 */
export function blobContext(
  doc: Document,
  line: number,
  hash: string,
): CodeLine[] {
  const m = /^#L(\d+)(?:-L(\d+))?$/.exec(hash);
  const [start, end] = m ? [Number(m[1]), Number(m[2] ?? m[1])] : [line, line];
  const [from, to] = line >= start && line <= end ? [start, end] : [line, line];
  const file = doc
    .querySelector<HTMLTextAreaElement>("#read-only-cursor-text-area")
    ?.value.split("\n");
  const lines: CodeLine[] = [];
  for (let n = from; n <= to; n++) {
    lines.push({
      line: n,
      text: file?.[n - 1] ?? doc.getElementById(`LC${n}`)?.textContent ?? "",
    });
  }
  return lines;
}

/** The blob view's line number drawn at height `y`; code there sits under a textarea. */
export function blobLine(doc: Document, y: number): HTMLElement | null {
  for (const el of doc.querySelectorAll<HTMLElement>(
    ".react-code-file-contents .react-line-number[data-line-number]",
  )) {
    const { top, bottom } = el.getBoundingClientRect();
    if (y >= top && y < bottom) return el;
  }
  return null;
}

/**
 * The ref and path a `/owner/repo/blob/{ref}/{path}` URL names. Branch names
 * may hold `/`, so GitHub's page data splits them when it is for this file.
 */
export function blobFile(
  doc: Document,
  pathname: string,
): { ref: string; path: string } | null {
  const rest = pathname.split("/").slice(3);
  if (rest[0] !== "blob" || rest.length < 3) return null;
  const tail = rest.slice(1).map(decodeURIComponent).join("/");
  try {
    const data = doc.querySelector(
      'script[data-target="react-app.embeddedData"]',
    )?.textContent;
    const route = data && JSON.parse(data).payload?.codeViewLayoutRoute;
    const { path, refInfo } = route ?? {};
    if (path && refInfo?.name && tail === `${refInfo.name}/${path}`)
      return { ref: refInfo.name, path };
  } catch {
    // Unreadable page data: fall back to the URL.
  }
  return {
    ref: rest[1],
    path: rest.slice(2).map(decodeURIComponent).join("/"),
  };
}

/** A pull request's head branch: the second ref in its header (base, then head). */
export function prHeadRef(doc: Document): string | null {
  const refs = doc.querySelectorAll(
    'a[class*="BranchName"], .commit-ref.css-truncate',
  );
  return refs[1]?.textContent?.trim() || null;
}
