//! Groups a pull request list into stacks: a PR stacks on another listed PR
//! when its base branch is that PR's head branch.

use std::collections::{HashMap, HashSet};

/// A run of the list: one PR, or a stack of them, base first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Group {
  /// A PR that is in no stack: its index in the list.
  Single(usize),
  /// The stack's PRs as `(index, depth)`, each after the PR it stacks on.
  /// Depth grows only where a PR has more than one PR stacked on it, so a
  /// straight stack stays at depth 0.
  Stack(Vec<(usize, usize)>),
}

impl Group {
  /// The list indices the group holds, in order.
  pub fn indices(&self) -> Vec<usize> {
    match self {
      Group::Single(ix) => vec![*ix],
      Group::Stack(rows) => rows.iter().map(|(ix, _)| *ix).collect(),
    }
  }
}

/// Groups PRs given as `(head, base)` branches. Each group sits where its
/// first PR in the list did; the rest keep their order.
pub fn group(prs: &[(&str, &str)]) -> Vec<Group> {
  let mut by_head = HashMap::new();
  for (ix, (head, _)) in prs.iter().enumerate() {
    by_head.entry(*head).or_insert(ix);
  }
  let mut parent: Vec<Option<usize>> = prs
    .iter()
    .enumerate()
    .map(|(ix, (_, base))| by_head.get(base).copied().filter(|p| *p != ix))
    .collect();
  // A cycle has no base: the PR the walk meets twice becomes its root.
  for start in 0..prs.len() {
    let mut seen = HashSet::new();
    let mut at = start;
    while let Some(up) = parent[at] {
      if !seen.insert(at) {
        parent[at] = None;
        break;
      }
      at = up;
    }
  }
  let mut children = vec![Vec::new(); prs.len()];
  for (ix, up) in parent.iter().enumerate() {
    if let Some(up) = up {
      children[*up].push(ix);
    }
  }
  let mut groups: Vec<(usize, Group)> = (0..prs.len())
    .filter(|ix| parent[*ix].is_none())
    .map(|root| {
      let mut rows = Vec::new();
      let mut todo = vec![(root, 0)];
      while let Some((ix, depth)) = todo.pop() {
        rows.push((ix, depth));
        let next = depth + usize::from(children[ix].len() > 1);
        todo.extend(children[ix].iter().rev().map(|c| (*c, next)));
      }
      let first = rows.iter().map(|(ix, _)| *ix).min().unwrap_or(root);
      let group = if rows.len() == 1 {
        Group::Single(root)
      } else {
        Group::Stack(rows)
      };
      (first, group)
    })
    .collect();
  groups.sort_by_key(|(first, _)| *first);
  groups.into_iter().map(|(_, g)| g).collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use Group::{Single, Stack};

  #[test]
  fn unrelated_prs_stay_single_in_order() {
    let groups = group(&[("a", "main"), ("b", "main")]);
    assert_eq!(groups, [Single(0), Single(1)]);
  }

  #[test]
  fn a_straight_stack_is_one_group_base_first() {
    // Newest first, as GitHub lists them.
    let groups = group(&[("c", "b"), ("x", "main"), ("b", "a"), ("a", "main")]);
    assert_eq!(groups, [Stack(vec![(3, 0), (2, 0), (0, 0)]), Single(1)]);
  }

  #[test]
  fn a_fork_indents_its_branches() {
    let groups = group(&[("a", "main"), ("b", "a"), ("c", "a"), ("d", "c")]);
    assert_eq!(groups, [Stack(vec![(0, 0), (1, 1), (2, 1), (3, 1)])]);
  }

  #[test]
  fn a_stack_whose_base_is_not_listed_starts_at_its_lowest_listed_pr() {
    let groups = group(&[("c", "b"), ("b", "a")]);
    assert_eq!(groups, [Stack(vec![(1, 0), (0, 0)])]);
  }

  #[test]
  fn a_cycle_is_still_grouped_once() {
    let groups = group(&[("a", "b"), ("b", "a")]);
    assert_eq!(groups.iter().flat_map(Group::indices).count(), 2);
    assert_eq!(groups.len(), 1);
  }

  #[test]
  fn a_pr_onto_itself_is_single() {
    assert_eq!(group(&[("a", "a")]), [Single(0)]);
  }

  #[test]
  fn indices_lists_a_group_in_order() {
    assert_eq!(Stack(vec![(2, 0), (0, 1)]).indices(), [2, 0]);
    assert_eq!(Single(4).indices(), [4]);
  }
}
