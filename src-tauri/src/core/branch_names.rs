//! Names for new branches. Treq adds a short random suffix to every branch it
//! creates, so two workspaces, or a workspace and a teammate's branch, never
//! claim the same name on the remote.

/// `requested` with `-{suffix}` appended. When a leading part of `requested`
/// is already a branch (`studio` for `studio/copy-id`), git can't store both
/// refs, so the `/` separators become `-` first: `studio-copy-id-{suffix}`.
pub fn unique_branch_name(
  requested: &str,
  is_taken: impl Fn(&str) -> bool,
  suffix: &str,
) -> String {
  let under_a_branch = requested
    .match_indices('/')
    .any(|(i, _)| requested.get(..i).is_some_and(&is_taken));
  let base = if under_a_branch {
    requested.replace('/', "-")
  } else {
    requested.to_string()
  };
  format!("{base}-{suffix}")
}

/// Six lowercase base-36 characters.
pub fn random_suffix() -> String {
  const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
  let mut n = uuid::Uuid::new_v4().as_u128();
  (0..6)
    .map(|_| {
      let c = ALPHABET[(n % 36) as usize] as char;
      n /= 36;
      c
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn none_taken(_: &str) -> bool {
    false
  }

  #[test]
  fn appends_suffix() {
    assert_eq!(
      unique_branch_name("feat-x", none_taken, "a1b2c3"),
      "feat-x-a1b2c3"
    );
  }

  #[test]
  fn keeps_slashes_without_a_prefix_conflict() {
    assert_eq!(
      unique_branch_name("treq/copy-id", none_taken, "a1b2c3"),
      "treq/copy-id-a1b2c3"
    );
  }

  #[test]
  fn flattens_when_a_leading_segment_is_a_branch() {
    let taken = |name: &str| name == "studio";
    assert_eq!(
      unique_branch_name("studio/replica-copy-id", taken, "a1b2c3"),
      "studio-replica-copy-id-a1b2c3"
    );
  }

  #[test]
  fn flattens_when_a_deeper_prefix_is_a_branch() {
    let taken = |name: &str| name == "a/b";
    assert_eq!(unique_branch_name("a/b/c", taken, "a1b2c3"), "a-b-c-a1b2c3");
  }

  #[test]
  fn full_name_being_taken_is_not_a_prefix_conflict() {
    let taken = |name: &str| name == "treq/x";
    assert_eq!(
      unique_branch_name("treq/x", taken, "a1b2c3"),
      "treq/x-a1b2c3"
    );
  }

  #[test]
  fn random_suffix_is_six_base36_chars_and_varies() {
    let a = random_suffix();
    assert_eq!(a.len(), 6);
    assert!(a
      .chars()
      .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
    assert_ne!(a, random_suffix());
  }
}
