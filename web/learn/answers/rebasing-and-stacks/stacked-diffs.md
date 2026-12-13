---
sidebar_position: 3
description: "Stacked diffs are a chain of small dependent changes, each reviewed alone. How they differ from stacked PRs, and where the idea came from."
---

# Stacked Diffs vs Stacked PRs: What Are Stacked Diffs?

_A stacked diff is one small change in a chain, where each change builds on the one below and gets its own review. Stacked PRs are the same idea built from branches and pull requests._

**Stacked diffs** split a large change into an ordered series of small changes. Each one is reviewed on its own, and each one depends on the change below it. The term is tied to Phabricator, the review tool that began at Facebook, where a change under review is a revision made from a diff. Git and GitHub users usually build the same thing as [stacked PRs](/learn/concepts/git/stacked-prs).

## What is the difference between stacked diffs and stacked PRs?

The unit of review differs. In a stacked diff workflow, the unit is one commit-sized change, and the tool tracks how changes depend on each other. In a stacked PR workflow, the unit is a branch with a pull request, and each pull request targets the branch below it. The review idea is the same.

| | Stacked diffs | Stacked PRs |
| --- | --- | --- |
| Unit of review | One change, usually one commit | One branch and its pull request |
| Where it started | Phabricator's Differential, at Facebook | Git hosts such as GitHub |
| What tracks the order | The review tool | Each PR's base branch |
| Updating a lower layer | Amend the change, then restack the ones above | Rebase every branch above it |
| Tools today | Phorge, Sapling | GitHub stacked PRs and `gh stack`, Graphite, Treq |

## Where did stacked diffs come from?

Evan Priestley built Phabricator at Facebook and left in 2011 to develop it at his company, Phacility. Its review tool, Differential, reviews changes before they are pushed. Each change is a Differential Revision, created from a diff. On June 1, 2021, Phacility announced it was winding down and moved Phabricator to minimal maintenance. The community fork Phorge announced a stable release on September 7, 2022.

Meta's own source control system, Sapling, keeps the commit-first model. Its docs describe "working with stacks of commits" as a core feature, and amending the first commit restacks the ones above it on its own. Sources: [Phabricator](https://en.wikipedia.org/wiki/Phabricator), [Differential user guide](https://secure.phabricator.com/book/phabricator/article/differential/) and [Sapling introduction](https://sapling-scm.com/docs/introduction/), checked December 9, 2026.

## How do you do stacked diffs in Git?

Git has no review tool of its own, so on GitHub you stack branches. GitHub's stacked pull requests are "two or more pull requests in the same repository", each based on the branch below. The `gh stack` CLI extension creates the branches, keeps them rebased and opens the linked pull requests. Plain Git works too.

```bash
git switch -c auth/schema main      # layer 1, PR targets main
# edit and commit
git switch -c auth/service          # layer 2, PR targets auth/schema
# edit and commit
git rebase --update-refs main       # after layer 1 changes, from the top branch
```

`--update-refs` needs Git 2.38 or newer. [Rebase a whole stack with --update-refs](./git-rebase-update-refs.md) walks through it, and [rebase a stack after a squash merge](./rebase-stack-after-squash-merge.md) covers the case where the bottom layer lands as one squashed commit.

## How Treq Handles It

Treq stacks [workspaces](/docs/concepts/workspaces) instead of commits or pull requests. Each coding agent writes one layer in its own workspace. When a lower workspace changes, Treq rebases the workspaces above it and sends any conflict back to the agent. You review each layer locally, then push the stack as ordinary GitHub pull requests.

## Related

- [Rebase a whole stack with --update-refs](./git-rebase-update-refs.md): move every branch in a stack with one command
- [What are stacked PRs?](/learn/concepts/git/stacked-prs): the branch model, GitHub setup and agent-generated stacks
- [Treq vs GitHub stacked PRs](/compare/treq-vs-github-stacked-prs): native PR stacks and `gh stack` compared with local stacked workspaces
- [Best Graphite alternatives](/compare/best-graphite-alternatives): stacking tools compared
