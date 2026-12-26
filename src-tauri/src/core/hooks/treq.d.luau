-- Types for Treq's Lua hooks. Written by `treq hooks types`.
-- Point luau-lsp at this file: "luau-lsp.types.definitionFiles": ["treq.d.luau"]

type Issue = { key: string, url: string?, title: string? }

type Workspace = {
  id: number,
  branch: string,
  title: string,
  description: string?,
  -- The branch it merges into. nil means the default branch.
  target: string?,
  path: string,
  archived: boolean,
  issue: Issue?,
}

type PullRequest = {
  number: number,
  title: string,
  url: string,
  state: "open" | "closed" | "merged",
  draft: boolean,
}

-- Every event also has `event`, `repo` and `origin`: "treq", or "hook" when a
-- hook's own action caused it. `workspace` is nil for the home checkout.
type Common = { event: string, repo: string, origin: "treq" | "hook" }
type InWorkspace = Common & { workspace: Workspace? }
type OfPullRequest = Common & { workspace: Workspace, pr: PullRequest }

type Creating = Common & {
  branch: string,
  title: string?,
  description: string?,
  source_branch: string?,
  sparse: { string },
  symlinks: { string },
  issue: Issue?,
}
type CreatingChanges = {
  branch: string?,
  title: string?,
  description: string?,
  source_branch: string?,
  sparse: { string }?,
  symlinks: { string }?,
}
type Merging = Common & {
  workspace: Workspace,
  message: string,
  strategy: "merge" | "squash" | "rebase",
  target: string?,
  github: boolean,
}
type AgentStarting = InWorkspace & { prompt: string?, agent: string?, mode: "edit" | "plan" }

-- on_error decides what a failing before hook does: "warn" (the default) lets
-- the operation go on, "block" stops it.
type Options = { on_error: ("warn" | "block")? }

type On =
  ((event: "workspace.creating", fn: (e: Creating) -> CreatingChanges?) -> ())
  & ((event: "workspace.merging", fn: (e: Merging) -> { message: string?, strategy: string? }?) -> ())
  & ((event: "commit.creating", fn: (e: InWorkspace & { message: string, files: { string } }) -> { message: string? }?) -> ())
  & ((event: "push.starting", fn: (e: InWorkspace & { branch: string }) -> ()) -> ())
  & ((event: "agent.starting", fn: (e: AgentStarting) -> { prompt: string?, agent: string?, mode: string? }?) -> ())
  & ((event: "workspace.created" | "workspace.archived" | "workspace.deleted", fn: (e: Common & { workspace: Workspace }) -> ()) -> ())
  & ((event: "workspace.ready", fn: (e: Common & { workspace: Workspace, setup: "passed" | "failed" | "none" }) -> ()) -> ())
  & ((event: "workspace.rebased" | "workspace.pulled", fn: (e: Common & { workspace: Workspace, conflicts: boolean }) -> ()) -> ())
  & ((event: "workspace.conflicted", fn: (e: Common & { workspace: Workspace, files: { string } }) -> ()) -> ())
  & ((event: "workspace.merged", fn: (e: Common & { workspace: Workspace, target: string, github: boolean, children: { Workspace } }) -> ()) -> ())
  & ((event: "commit.created", fn: (e: InWorkspace & { message: string }) -> ()) -> ())
  & ((event: "push.finished", fn: (e: InWorkspace & { branch: string }) -> ()) -> ())
  & ((event: "agent.idle" | "agent.asking", fn: (e: InWorkspace & { agent: string }) -> ()) -> ())
  & ((event: "agent.exited", fn: (e: InWorkspace) -> ()) -> ())
  & ((event: "check.finished", fn: (e: InWorkspace & { workflow: string, status: "passed" | "failed", log_tail: string }) -> ()) -> ())
  & ((event: "pr.opened", fn: (e: OfPullRequest) -> ()) -> ())
  & ((event: "pr.ci_changed", fn: (e: OfPullRequest & { ci: "success" | "failure" | "pending", previous: string?, failed: { string } }) -> ()) -> ())
  & ((event: "pr.review_changed", fn: (e: OfPullRequest & { review: string, previous: string? }) -> ()) -> ())
  & ((event: string, options: Options, fn: (e: any) -> any) -> ())

type AnyWorkspace = Workspace | number

-- The calls under "after hooks only" raise an error in a before hook.
declare treq: {
  on: On,
  -- Stops the operation. Before hooks only.
  veto: (reason: string) -> never,
  log: (...any) -> (),
  json: { encode: (value: any) -> string, decode: (text: string) -> any },

  workspace: {
    get: (id: AnyWorkspace) -> Workspace?,
    list: () -> { Workspace },
    -- The workspaces stacked on this one.
    children: (workspace: AnyWorkspace) -> { Workspace },
    has_changes: (workspace: AnyWorkspace) -> boolean,
    -- After hooks only.
    create: (options: { branch: string, title: string?, description: string?, source_branch: string? }) -> Workspace,
    set: (workspace: AnyWorkspace, fields: { title: string?, description: string?, target: string? }) -> Workspace,
    archive: (workspace: AnyWorkspace) -> (),
  },
  checks: {
    last: (workspace: AnyWorkspace, workflow: string?) -> { workflow: string, status: string }?,
    -- After hooks only.
    run: (workspace: AnyWorkspace, workflow: string?) -> { status: string, workflows: { { workflow: string, status: string } } },
  },
  store: {
    get: (key: string) -> any,
    -- After hooks only.
    set: (key: string, value: any) -> (),
    delete: (key: string) -> (),
  },

  -- After hooks only.
  commit: (workspace: AnyWorkspace, message: string) -> (),
  push: (workspace: AnyWorkspace) -> (),
  agent: {
    start: (workspace: AnyWorkspace, options: { prompt: string, agent: string?, mode: ("edit" | "plan")? }) -> (),
    -- Types into an idle agent. An error when none is idle.
    send: (workspace: AnyWorkspace, message: string) -> (),
  },
  pr: {
    get: (workspace: AnyWorkspace) -> PullRequest?,
    -- Pushes first. A draft unless `draft` is false.
    open: (workspace: AnyWorkspace, options: { title: string?, body: string?, draft: boolean? }?) -> { number: number },
  },
  exec: (
    command: string,
    options: { workspace: AnyWorkspace?, env: { [string]: string }?, timeout: number? }?
  ) -> { ok: boolean, code: number?, stdout: string, stderr: string },
  notify: (message: string) -> (),
}
