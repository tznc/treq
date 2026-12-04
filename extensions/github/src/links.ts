const enc = encodeURIComponent;

/** Claude Code on the web, with `repo` preselected. */
export const claudeUrl = (repo: string): string =>
  `https://claude.ai/code?repositories=${enc(repo)}`;

/** Codex on the web: it takes no repository or prompt in its URL. */
export const CODEX_WEB_URL = "https://chatgpt.com/codex";

/** Focuses the Treq window open on GitHub repository `repo`. */
export const treqRepoUrl = (repo: string): string =>
  `treq://repo/open?repo=${enc(repo)}`;

/** Shows pull request `number` of `repo` in Treq. */
export const treqPrUrl = (repo: string, number: number): string =>
  `treq://pr/open?repo=${enc(repo)}&number=${number}`;

/** Claude Code on the web, with `repo` preselected and `prompt` prefilled. */
export const claudePromptUrl = (repo: string, prompt: string): string =>
  `${claudeUrl(repo)}&prompt=${enc(prompt)}`;

/** A new task in the Codex app with `prompt` in its composer. */
export const codexAppUrl = (prompt: string): string =>
  `codex://new?prompt=${enc(prompt)}`;

/**
 * Starts an agent with `prompt` in Treq, in the window open on GitHub
 * repository `repo`: on `branch`'s workspace, else its home repository.
 */
export const treqAgentUrl = (
  repo: string,
  branch: string | null,
  prompt: string,
): string =>
  `treq://agent/start?repo=${enc(repo)}${branch ? `&branch=${enc(branch)}` : ""}&prompt=${enc(prompt)}`;
