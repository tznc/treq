#!/usr/bin/env node
// A stand-in `gh` for the landing capture: answers the calls the app makes
// (PR status, checks, the GitHub panel's lists, review threads) with fixture
// data for lorem-ipsum/event-bus. No network, no token.
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
if (process.env.TREQ_FAKE_GH_LOG) {
  const log = process.env.TREQ_FAKE_GH_LOG;
  appendFileSync(log, `${JSON.stringify(args)}\n`);
  // The calls that have answered, so the capture can wait on one.
  const exits = join(dirname(log), "gh-exits.log");
  process.on("exit", () => appendFileSync(exits, `${JSON.stringify(args)}\n`));
}
// A QA spec signs gh out by leaving this file in HOME.
if (existsSync(join(process.env.HOME ?? "", "fake-gh-signed-out"))) {
  process.stderr.write("To get started with GitHub CLI, please run:  gh auth login\n");
  process.exit(4);
}
const has = (flag) => args.includes(flag);
const after = (flag) => args[args.indexOf(flag) + 1];
const field = (prefix) =>
  args.find((arg) => arg.startsWith(`${prefix}=`))?.slice(prefix.length + 1);

const REPO = "https://github.com/lorem-ipsum/event-bus";
const author = (login) => ({ login, avatarUrl: null });
/** Pull requests assigned to octocat, none of them octocat's own. */
const ASSIGNED_TO_OCTOCAT = new Set([409, 421]);

const prs = [
  {
    number: 418,
    title: "feat: handle empty event messages",
    headRefName: "feat/empty-event-message",
    baseRefName: "feat/event-ingest",
    mergeStateStatus: "UNSTABLE",
  },
  {
    number: 421,
    title: "fix: retry Slack webhooks on 429",
    headRefName: "fix/slack-retry",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
    author: author("alice"),
    createdAt: "2026-08-12T09:00:00Z",
  },
  {
    number: 412,
    title: "feat: ingest Discord and Slack events",
    headRefName: "feat/event-ingest",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
  },
  {
    number: 415,
    title: "feat(spool): fail readiness when the spool queue is unreachable",
    headRefName: "feat/spool-readiness",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
    author: author("erin"),
    createdAt: "2026-08-08T09:00:00Z",
    body: [
      "## Summary",
      "",
      "`/readyz` now returns **503** while the spool queue can't be reached, so the",
      "load balancer stops routing ingest traffic to a pod that would drop it.",
      "",
      "- Probes the queue with a 500 ms timeout",
      "- Keeps `/healthz` green, so the pod isn't restarted",
    ].join("\n"),
  },
  {
    number: 409,
    title: "docs: add the ingest runbook",
    headRefName: "docs/ingest-runbook",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
    author: author("bob"),
    createdAt: "2026-07-29T09:00:00Z",
  },
  {
    number: 401,
    title: "feat: keyvalues cache",
    headRefName: "feat/keyvalues-cache",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
  },
  {
    number: 388,
    title: "feat: alerting logs",
    headRefName: "feat/alerting-logs",
    baseRefName: "main",
    mergeStateStatus: "CLEAN",
    state: "MERGED",
  },
].map((pr) => ({
  state: "OPEN",
  url: `${REPO}/pull/${pr.number}`,
  author: author("octocat"),
  labels: [],
  createdAt: "2026-08-01T10:00:00Z",
  updatedAt: "2026-08-12T10:00:00Z",
  isDraft: false,
  body: "",
  comments: [],
  ...pr,
}));

// QA specs change a PR on "GitHub" by writing `$HOME/fake-gh-prs.json`:
// fields to merge over a fixture PR, by head branch.
const overrides = join(process.env.HOME ?? "", "fake-gh-prs.json");
if (existsSync(overrides)) {
  const changes = JSON.parse(readFileSync(overrides, "utf8"));
  for (const pr of prs) Object.assign(pr, changes[pr.headRefName]);
}
// `gh pr edit` titles and bodies, kept beside the call log so later calls
// see them, as GitHub would.
const prEditsFile = process.env.TREQ_FAKE_GH_LOG
  ? join(dirname(process.env.TREQ_FAKE_GH_LOG), "gh-pr-edits.json")
  : null;
const prEdits =
  prEditsFile && existsSync(prEditsFile)
    ? JSON.parse(readFileSync(prEditsFile, "utf8"))
    : {};
for (const pr of prs) Object.assign(pr, prEdits[pr.number]);

const issues = [
  {
    number: 77,
    title: "Empty event payloads drop the Discord body",
    author: author("alice"),
    createdAt: "2026-08-10T10:00:00Z",
  },
  {
    number: 81,
    title: "Document retry/backoff for ingest",
    author: author("bob"),
    createdAt: "2026-08-11T10:00:00Z",
  },
  {
    number: 74,
    title: "Slack thread replies arrive out of order",
    author: author("carol"),
    createdAt: "2026-08-06T10:00:00Z",
  },
  {
    number: 69,
    title: "Alerting logs miss the provider name",
    author: author("dave"),
    createdAt: "2026-08-02T10:00:00Z",
  },
  {
    number: 66,
    title: "Web feed shows raw JSON for bot messages",
    author: author("erin"),
    createdAt: "2026-07-30T10:00:00Z",
  },
  {
    number: 61,
    title: "Cache keys collide across workspaces",
    author: author("frank"),
    createdAt: "2026-07-27T10:00:00Z",
  },
  {
    number: 58,
    title: "Add a dead-letter queue for failed deliveries",
    author: author("alice"),
    createdAt: "2026-07-24T10:00:00Z",
  },
].map((issue) => ({
  state: "OPEN",
  url: `${REPO}/issues/${issue.number}`,
  updatedAt: issue.createdAt,
  labels: { nodes: [] },
  ...issue,
}));

function check(name, bucket, minutes) {
  const started = new Date(Date.parse("2026-08-12T10:00:00Z"));
  const completed = new Date(started.getTime() + minutes * 60_000);
  return {
    name,
    bucket,
    link: `${REPO}/actions/runs/${name}`,
    startedAt: started.toISOString(),
    completedAt: bucket === "pending" ? null : completed.toISOString(),
  };
}

const checks = {
  "feat/empty-event-message": [
    check("build", "pass", 4),
    check("test", "fail", 2),
    check("lint", "pass", 1),
    check("typecheck", "pending", 1),
  ],
  "feat/event-ingest": [
    check("build", "pass", 3),
    check("test", "pass", 9),
    check("lint", "pass", 1),
    check("typecheck", "pass", 2),
  ],
  "feat/keyvalues-cache": [
    check("build", "pass", 2),
    check("test", "pass", 5),
    check("lint", "pass", 1),
    // The WIP app's check run: in progress for as long as the title says
    // WIP, with no details URL.
    { name: "WIP", bucket: "pending", link: "" },
  ],
  "feat/alerting-logs": [check("build", "pass", 3), check("test", "pass", 8)],
};

// `gh pr list --json statusCheckRollup`, which the header reads its checks
// from, as check runs.
const CONCLUSION = { pass: "SUCCESS", fail: "FAILURE", skipping: "SKIPPED", cancel: "CANCELLED" };
function rollupEntry(c) {
  return {
    __typename: "CheckRun",
    name: c.name,
    status: c.bucket === "pending" ? "IN_PROGRESS" : "COMPLETED",
    conclusion: CONCLUSION[c.bucket] ?? null,
    detailsUrl: c.link,
    startedAt: c.startedAt,
    completedAt: c.completedAt,
  };
}
for (const pr of prs) pr.statusCheckRollup = (checks[pr.headRefName] ?? []).map(rollupEntry);

const reviewThreads = {
  418: [
    // The phone's #418 diff is web/src/events/post.ts (mobile/app.ts).
    {
      id: "PRRT_post_suggestion",
      isResolved: false,
      isOutdated: false,
      path: "web/src/events/post.ts",
      line: 5,
      diffSide: "RIGHT",
      comments: {
        nodes: [
          {
            id: "PRRC_post_suggestion",
            body: "Trim before checking length:\n\n```suggestion\n    typeof body.event_message === \"string\" && body.event_message.trim().length > 0\n```",
            createdAt: "2026-08-12T16:10:00Z",
            url: `${REPO}/pull/418#discussion_r4`,
            diffHunk:
              '@@ -1,5 +1,5 @@\n import type { EventBody } from "../../../api/src/schema";\n \n export async function postEvent(body: EventBody): Promise<Response> {\n-  const message = body.event_message;\n+  const message =\n+    typeof body.event_message === "string" && body.event_message.length > 0',
            author: { ...author("zoe"), databaseId: 42 },
          },
        ],
      },
    },
    {
      id: "PRRT_client_suggestion",
      isResolved: false,
      isOutdated: false,
      path: "packages/web/src/lib/client.ts",
      line: 5,
      diffSide: "RIGHT",
      comments: {
        nodes: [
          {
            id: "PRRC_client_suggestion",
            body: "Trim before checking length:\n\n```suggestion\n    typeof body.event_message === \"string\" && body.event_message.trim().length > 0\n```",
            createdAt: "2026-08-12T16:10:00Z",
            url: `${REPO}/pull/418#discussion_r3`,
            diffHunk:
              '@@ -0,0 +1,5 @@\n+import type { EventBody } from "../../../api/src/schema";\n+\n+export async function postEvent(body: EventBody): Promise<Response> {\n+  const message =\n+    typeof body.event_message === "string" && body.event_message.length > 0',
            author: author("zoe"),
          },
        ],
      },
    },
    {
      id: "PRRT_client_stringify",
      isResolved: true,
      isOutdated: false,
      path: "packages/web/src/lib/client.ts",
      line: 7,
      diffSide: "RIGHT",
      comments: {
        nodes: [
          {
            id: "PRRC_client_stringify",
            body: "JSON.stringify is the right fallback when event_message is empty.",
            createdAt: "2026-08-12T14:22:00Z",
            url: `${REPO}/pull/418#discussion_r1`,
            diffHunk:
              '@@ -0,0 +1,7 @@\n+import type { EventBody } from "../../../api/src/schema";\n+\n+export async function postEvent(body: EventBody): Promise<Response> {\n+  const message =\n+    typeof body.event_message === "string" && body.event_message.length > 0\n+      ? body.event_message\n+      : JSON.stringify(body);',
            author: author("octocat"),
            reactionGroups: [
              { content: "THUMBS_UP", viewerHasReacted: false, reactors: { totalCount: 2 } },
              { content: "ROCKET", viewerHasReacted: true, reactors: { totalCount: 1 } },
            ],
          },
          {
            id: "PRRC_client_stringify_reply",
            body: "Agreed :robot: **one caveat**:\n\n- `JSON.stringify` drops `undefined` fields\n- see [MDN](https://developer.mozilla.org/)",
            createdAt: "2026-08-12T15:02:00Z",
            url: `${REPO}/pull/418#discussion_r2`,
            diffHunk: "",
            author: author("hubot"),
          },
        ],
      },
    },
  ],
};

// QA specs add review threads by writing `$HOME/fake-gh-review-threads.json`:
// threads by PR number, after the fixture's.
const threadOverrides = join(process.env.HOME ?? "", "fake-gh-review-threads.json");
if (existsSync(threadOverrides)) {
  for (const [n, extra] of Object.entries(JSON.parse(readFileSync(threadOverrides, "utf8")))) {
    reviewThreads[n] = [...(reviewThreads[n] ?? []), ...extra];
  }
}

// Issue #77's conversation, with reactions as `gh issue view` reports them
// and whether octocat reacted, as GraphQL `nodes` reports it.
const issueComments = {
  77: [
    {
      id: "IC_discord_body",
      body: "Reproduced with a Discord embed-only message: the body comes through as an empty string.",
      author: author("bob"),
      createdAt: "2026-08-10T12:00:00Z",
      reactionGroups: [
        { content: "THUMBS_UP", users: { totalCount: 3 } },
        { content: "HEART", users: { totalCount: 1 } },
        { content: "EYES", users: { totalCount: 2 } },
      ],
    },
    {
      id: "IC_discord_fix",
      body: "Falling back to the serialized payload should cover it.",
      author: author("alice"),
      createdAt: "2026-08-10T15:30:00Z",
      reactionGroups: [],
    },
  ],
};
const viewerReacted = { IC_discord_body: ["THUMBS_UP"] };

function pick(item, fields) {
  return Object.fromEntries(fields.split(",").map((key) => [key, item[key]]));
}

function out(value) {
  process.stdout.write(`${JSON.stringify(value)}\n`);
  process.exit(0);
}

function fail(message) {
  process.stderr.write(`${message}\n`);
  process.exit(1);
}

const [group, command] = args;
const branch = args[args.indexOf("--") + 1];

if (group === "--version") out("gh version 2.60.0 (fake)");
if (group === "extension" && command === "list") {
  process.stdout.write("gh stack\tgithub/gh-stack\tv0.4.1\n");
  process.exit(0);
}
if (group === "auth") {
  process.stdout.write(
    "github.com\n  ✓ Logged in to github.com account octocat\n",
  );
  process.exit(0);
}
if (group === "pr" && command === "list") {
  const state = after("--state");
  let list = prs.filter((pr) =>
    state === "all"
      ? true
      : state === "merged"
        ? pr.state === "MERGED"
        : pr.state === state.toUpperCase(),
  );
  if (has("--draft")) list = list.filter((pr) => pr.isDraft);
  // The signed-in user is octocat.
  if (after("--author") === "@me") list = list.filter((pr) => pr.author.login === "octocat");
  if ((after("--search") ?? "").split(/\s+/).includes("assignee:@me"))
    list = list.filter((pr) => ASSIGNED_TO_OCTOCAT.has(pr.number));
  let words = (has("--search") ? after("--search") : "")
    .split(/\s+/)
    .filter((word) => word && !word.includes(":"))
    .map((word) => word.toLowerCase());
  // QA hooks: "slow" holds the answer back so the search's loading state
  // can be captured, "unreachable" fails as the network would.
  if (words.includes("unreachable"))
    fail("HTTP 502: Bad Gateway (https://api.github.com/graphql)");
  if (words.includes("slow")) {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 4000);
    words = words.filter((word) => word !== "slow");
  }
  list = list.filter((pr) => words.every((word) => pr.title.toLowerCase().includes(word)));
  out(list.map((pr) => pick(pr, after("--json"))));
}
if (group === "pr" && command === "edit") {
  const number = args[2];
  const edit = { ...prEdits[number] };
  if (has("--title")) edit.title = after("--title");
  if (has("--body-file")) edit.body = readFileSync(0, "utf8");
  if (prEditsFile) {
    writeFileSync(prEditsFile, JSON.stringify({ ...prEdits, [number]: edit }));
  }
  process.exit(0);
}
// `gh pr close` and `gh pr reopen`: later calls see the new state, as GitHub would.
if (group === "pr" && (command === "close" || command === "reopen")) {
  const number = args[2];
  if (prEditsFile) {
    const state = command === "close" ? "CLOSED" : "OPEN";
    const edit = { ...prEdits[number], state };
    writeFileSync(prEditsFile, JSON.stringify({ ...prEdits, [number]: edit }));
  }
  process.exit(0);
}
// `gh pr ready`: later calls see the PR out of draft.
if (group === "pr" && command === "ready") {
  const number = args[2];
  if (prEditsFile) {
    const edit = { ...prEdits[number], isDraft: has("--undo") };
    writeFileSync(prEditsFile, JSON.stringify({ ...prEdits, [number]: edit }));
  }
  process.exit(0);
}
// Pull requests from contributors' forks, which only `gh pr view <number>`
// finds: kept out of the lists so other specs' counts don't change.
const forkPrs = [
  { number: 430, title: "fix: typo in the README", headRefName: "fix/readme-typo" },
  { number: 431, title: "feat: batch inserts", headRefName: "main" },
].map((pr) => ({
  state: "OPEN",
  url: `${REPO}/pull/${pr.number}`,
  author: author("contrib"),
  labels: [],
  baseRefName: "main",
  mergeStateStatus: "CLEAN",
  createdAt: "2026-08-01T10:00:00Z",
  updatedAt: "2026-08-12T10:00:00Z",
  isDraft: false,
  body: "",
  comments: [],
  isCrossRepository: true,
  headRepositoryOwner: { login: "contrib" },
  headRepository: { name: "event-bus" },
  ...pr,
}));
if (group === "pr" && command === "view") {
  const key = has("--") ? branch : args[2];
  const pr =
    prs.find((p) => p.headRefName === key || String(p.number) === key) ??
    forkPrs.find((p) => String(p.number) === key);
  if (!pr) fail(`no pull requests found for branch "${key}"`);
  out(pick(pr, after("--json")));
}
if (group === "pr" && command === "checks") {
  const key = has("--")
    ? branch
    : prs.find((p) => String(p.number) === args[2])?.headRefName;
  const list = checks[key];
  if (!list) fail(`no pull requests found for branch "${key}"`);
  out(list);
}
if (group === "pr" && command === "diff") {
  // A test can give a PR a diff, and change it mid-run, by writing
  // pr-diff-<n>.diff next to this script, or fake-gh-pr-diff-<n>.diff in
  // HOME on a host where the script's folder isn't writable; read on every call.
  const name = `pr-diff-${args[2]}.diff`;
  const file = [
    join(dirname(fileURLToPath(import.meta.url)), name),
    join(process.env.HOME ?? "", `fake-gh-${name}`),
  ].find((f) => existsSync(f));
  if (file) process.stdout.write(readFileSync(file, "utf8"));
  process.exit(0);
}
// "Commit suggestion": the PR's head, the file at it, and the new contents.
const apiPath = group === "api" ? args.find((a) => a.startsWith("repos/")) : undefined;
if (apiPath && /\/pulls\/\d+$/.test(apiPath)) {
  out({ head: { ref: "feat/empty-event-message", repo: { full_name: "lorem-ipsum/event-bus" } } });
}
if (apiPath?.includes("/contents/")) {
  if (args.includes("PUT")) {
    readFileSync(0, "utf8");
    out({ commit: { sha: "c0ffee" } });
  }
  const file = reviewThreads[418]
    .flatMap((t) => t.comments.nodes)
    .find((c) => c.id === "PRRC_client_suggestion")
    .diffHunk.split("\n")
    .slice(1)
    .map((l) => l.slice(1))
    .join("\n");
  out({ content: Buffer.from(`${file}\n`).toString("base64"), sha: "S1" });
}
if (group === "api" && /^repos\/[^/]+\/[^/]+\/pulls\/\d+\/reviews$/.test(command ?? "")) {
  out({ id: 1, state: "COMMENTED" });
}
if (group === "api" && command === "graphql") {
  const input =
    after("--input") === "-" ? JSON.parse(readFileSync(0, "utf8")) : null;
  const query = input?.query ?? field("query") ?? "";
  if (query.includes("nodes(ids")) {
    const comments = Object.values(issueComments).flat();
    out({
      data: {
        nodes: input.variables.ids.map((id) => {
          const comment = comments.find((c) => c.id === id);
          if (!comment) return null;
          return {
            id,
            reactionGroups: comment.reactionGroups.map(({ content, users }) => ({
              content,
              viewerHasReacted: (viewerReacted[id] ?? []).includes(content),
              reactors: users,
            })),
          };
        }),
      },
    });
  }
  if (query.includes("resolveReviewThread")) {
    out({ data: {} });
  }
  if (query.includes("addReaction") || query.includes("removeReaction")) {
    out({ data: {} });
  }
  if (query.includes("reviewThreads")) {
    out({
      data: {
        repository: {
          pullRequest: {
            reviewThreads: {
              pageInfo: { hasNextPage: false, endCursor: null },
              nodes: reviewThreads[field("number")] ?? [],
            },
          },
        },
      },
    });
  }
  if (query.includes("stack {")) {
    // The demo's two stacked pull requests are GitHub stack #7.
    const stacked = [412, 418];
    const stack = stacked.includes(Number(field("number")))
      ? {
          number: 7,
          baseRefName: "main",
          entries: {
            nodes: stacked.map((number, i) => ({
              position: i + 1,
              pullRequest: {
                number,
                headRefName: prs.find((pr) => pr.number === number).headRefName,
                state: "OPEN",
              },
            })),
          },
        }
      : null;
    out({ data: { repository: { pullRequest: { stack } } } });
  }
  if (query.includes("issues(")) {
    out({
      data: {
        repository: {
          issues: {
            nodes: query.includes("CLOSED") ? [] : issues,
            pageInfo: { hasNextPage: false, endCursor: null },
          },
        },
      },
    });
  }
  out({ data: {} });
}
if (group === "api" && command === "user") {
  if (after("--jq") === ".login") {
    process.stdout.write("octocat\n");
    process.exit(0);
  }
  out({ login: "octocat" });
}
// The merge preview's GitHub merge: squash by default, rebase merges off.
if (group === "repo" && command === "view") {
  out({
    viewerDefaultMergeMethod: "SQUASH",
    mergeCommitAllowed: true,
    squashMergeAllowed: true,
    rebaseMergeAllowed: false,
  });
}
if (group === "issue" && command === "view") {
  const issue = issues.find((i) => String(i.number) === args[2]);
  if (!issue) fail("issue not found");
  out({ ...issue, body: "", labels: [], comments: issueComments[issue.number] ?? [] });
}
fail(`fake gh: unsupported call: gh ${args.join(" ")}`);
