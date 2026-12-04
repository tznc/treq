// The fixture pull requests `fake-gh.mjs` answers with, importable by QA
// specs (a workspace on a PR's branch takes the PR's title as its name).
export const REPO = "https://github.com/lorem-ipsum/event-bus";
export const author = (login) => ({ login, avatarUrl: null });

export const prs = [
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
