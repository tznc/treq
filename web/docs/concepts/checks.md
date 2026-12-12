---
sidebar_position: 9
description: Workspace Checks run your install, lint, typecheck, and test commands from YAML workflows in a Treq workspace and record pass or fail per step.
---

import ThemeAwareImage from '@site/src/components/ThemeAwareImage';

# Workspace Checks

_How Treq runs shell-based check workflows inside a workspace and records pass or fail for each step._

Workspace Checks run the commands you define, such as install, lint, typecheck, and tests, inside a workspace. You write them as YAML workflows in your repository. Each step passes or fails on its exit code, and Treq keeps a run history with the output of every step.

Checks are on in every build. There is no preview switch.

## Defining Workflows

Treq reads every `.yaml` and `.yml` file in `.treq/workflows/` at the root of the repository. A workflow has a `name` and a set of `jobs`. Each job has an optional `name` and a list of `steps`. Each step has a `name` and a `run` command, and may set `working-directory` and `env`.

```yaml
name: CI
jobs:
  verify:
    name: Verify
    steps:
      - name: Install
        run: npm ci
      - name: Typecheck
        run: npm run typecheck
      - name: Unit tests
        run: npm test
        env:
          CI: "true"
```

A file that is not valid YAML in this shape is skipped. `working-directory` must be a relative path inside the workspace and cannot contain `..`. Treq runs each `run` command with `sh -c` in the workspace directory.

## Run a Check

Checks run against one workspace. You can start them from three places:

- **Workspace header.** The checks button summarizes the latest Treq runs and the pull request's GitHub checks together, such as `3/3 checks passed` or `1 of 4 checks failing`. Click it to open a popover. The **Treq checks** section lists each workflow with its latest run, such as `run #3 passed`, and a button that runs or re-runs that workflow. **Run all** runs every workflow, and **Setup** re-runs the setup script when one is configured. The button shows as soon as the repository has a workflow, before any run, and then reads `0/2 checks passed` for two workflows. It is hidden when there are no workflows and no pull request checks.
- **GitHub panel.** Open a pull request whose head branch has a Treq workspace. The **Treq checks** section lists each workflow and job with its latest status and run buttons. The button next to a job runs that job alone.
- **Command palette.** **Run checks…** runs every workflow in the current workspace. **Run check:** followed by a workflow name runs one workflow. Treq shows a notification when the run finishes. Until you [trust the repository](#trusting-a-repository), the palette offers only **Trust repository to run checks**.

<div style={{maxWidth: 364, margin: '0 auto'}}>
<ThemeAwareImage
  src="/img/docs/checks-popover-failing.png"
  alt="Header button reading 1 of 2 checks failing, with its popover listing CI run #1 failed and Typecheck run #2 passed under Treq checks, plus View logs and Run all"
  caption="CI failed on its last run. Inspect the failed row under Treq checks, then click View logs to read its output."
/>
</div>

| Behavior | Detail |
| --- | --- |
| Step order | Steps in a job run one after another. The first failing step stops the job. |
| Job concurrency | Running a workflow runs up to 4 of its jobs at the same time. |
| Step timeout | A step that runs longer than 60 seconds is terminated and counts as failed. |
| Run history | Running a workflow records one history entry. Running a single job records its own entry. |
| Output | Treq captures stdout and stderr for each step and stores it with the run. |

The **Logs** tab does not start checks. It only shows their output.

## Read Its Output

Treq stores the output of every step with its run. Open it in one of these ways:

- In the header checks popover, click **View logs**. The **Logs** tab opens with **All checks** selected.
- In the GitHub panel, click **Open in logs**. That workspace's **Logs** tab opens with **All checks** selected.
- Open the **Logs** tab and choose **Checks** as the log source.

On the **Logs** tab, the check filter button reads **All checks** until you pick workflows. Tick workflows in its menu to limit the feed and the chart to their runs. Click **Logs explorer** to query the output with SQL.

For a failing GitHub check, open the **GitHub checks** section of the header popover. It lists the pull request's checks, failed first, and each one opens its run on GitHub.

## Trusting a Repository

Workflows and the [setup script](#setup-script) run arbitrary shell commands from files in the repository. Treq does not run them until you select **Trust repository** in the header checks popover or the GitHub panel, or **Trust repository to run checks** in the command palette. The trust decision is stored per repository on your machine.

## Setup Script

If `.treq/config.yaml` sets a `setup_script`, Treq runs it when it creates a workspace in a repository you [trust](#trusting-a-repository). In a repository you have not trusted, Treq skips it, and the setup notice on the **Code** tab offers **Trust repository**. Checks wait until that script has finished or been skipped. If the script fails, checks can still run. **Setup** in the header checks popover, **Re-run setup script** in the setup notice on the **Code** tab, or **Re-run setup script** in the command palette runs it again.

## Autosave on Pass

When a run passes and the workspace has uncommitted changes, Treq commits them with a message that starts with `treq-autosave:` and lists up to two changed files. A failing run commits nothing.

## Scope

Workspace Checks run on your machine, inside the workspace. They are separate from GitHub Actions and do not replace your CI. For why agent output needs gates like these, see [Quality Gates for Agent Output](/learn/concepts/ai-engineering/quality-gates-for-agent-output).
