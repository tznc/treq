/** A numbered line of code. */
export type CodeLine = { line: number; text: string };

/** Lines of a file on a ref of a GitHub repository (`owner/name`). */
export type CodeAt = {
  repo: string;
  ref: string;
  path: string;
  lines: CodeLine[];
};

/** A review comment: who wrote it, and its text. */
export type Comment = { author: string; body: string };

/** A pull request review thread on a line of a file. */
export type ReviewThread = {
  repo: string;
  pr: number;
  path: string;
  /** The diff lines the thread shows, ending at the commented one. */
  lines: CodeLine[];
  comments: Comment[];
};

/** A failed GitHub Actions job. */
export type FailedCheck = {
  repo: string;
  branch: string | null;
  job: string;
  url: string;
  runId: string;
};

/** A pull request, as its page shows it. */
export type PullRequest = {
  repo: string;
  number: number;
  title: string;
  url: string;
  body: string;
};

/** At most this many lines are embedded; longer ranges keep the ends. */
const MAX_LINES = 10;
/** At most this many characters of a pull request's description. */
const MAX_BODY = 2000;

/** `lines` in a code fence, at most `MAX_LINES` of them: the ends of longer ones. */
function fence(lines: string[]): string {
  const half = MAX_LINES / 2;
  const shown =
    lines.length > MAX_LINES
      ? [...lines.slice(0, half), "…", ...lines.slice(-half)]
      : lines;
  return `\`\`\`\n${shown.join("\n")}\n\`\`\``;
}

/** `lines` with their numbers, right-aligned. */
function numbered(lines: CodeLine[]): string[] {
  const width = String(Math.max(...lines.map((l) => l.line))).length;
  return lines.map((l) => `${String(l.line).padStart(width)}  ${l.text}`);
}

/** `head`, then what the user typed when there is any. */
const withText = (head: string, text: string) =>
  text.trim() ? `${head}\n\n${text}` : head;

/** `text` after the file, line numbers and code it is about. */
export function codePrompt(at: CodeAt, text: string): string {
  const first = at.lines[0].line;
  const last = at.lines[at.lines.length - 1].line;
  const range = first === last ? `${first}` : `${first}-${last}`;
  return `${at.path}:${range} (${at.repo}@${at.ref})\n${fence(numbered(at.lines))}\n\n${text}`;
}

/** Asks to address a review thread: its line, code and comments, quoted. */
export function reviewPrompt(t: ReviewThread, text: string): string {
  const line = t.lines[t.lines.length - 1]?.line;
  const where = line ? `${t.path}:${line}` : t.path;
  const code = t.lines.length ? `\n${fence(numbered(t.lines))}` : "";
  const quoted = t.comments
    .map((c) => `> ${c.author}: ${c.body.trim().replace(/\n/g, "\n> ")}`)
    .join("\n>\n");
  return withText(
    `Address this review comment on ${t.repo}#${t.pr}.\n\n${where}${code}\n\n${quoted}`,
    text,
  );
}

/** Asks to fix a failed job, saying where its log is. */
export function checkPrompt(c: FailedCheck, text: string): string {
  const on = c.branch ? ` on ${c.branch}` : "";
  return withText(
    `Fix the failing check "${c.job}" in ${c.repo}${on}.\n${c.url}\nRead its log with \`gh run view ${c.runId} --log-failed\`.`,
    text,
  );
}

/** `text` after the pull request it is about and its description. */
export function prPrompt(pr: PullRequest, text: string): string {
  const body = pr.body.trim();
  const shown = body.length > MAX_BODY ? `${body.slice(0, MAX_BODY)}…` : body;
  const head = `Pull request ${pr.repo}#${pr.number}: ${pr.title}\n${pr.url}`;
  return `${shown ? `${head}\n\n${shown}` : head}\n\n${text}`;
}

/** `text` after a code block and where it is from. */
export function snippetPrompt(
  s: { source: string; code: string },
  text: string,
): string {
  const lines = s.code.replace(/\n$/, "").split("\n");
  return `From ${s.source}:\n${fence(lines)}\n\n${text}`;
}
