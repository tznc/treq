use crate::common::TestRepo;

#[test]
fn follows_lines_moved_in_the_uncommitted_working_copy() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo
    .create_workspace_with_commit(
      "feat/history",
      "a.ts",
      "export const one = 1;\nexport function f() {\n  return 1;\n}\n",
      None,
    )
    .expect("workspace");
  let dir = repo.workspace_full_path(&ws);
  // Uncommitted: f moves into b.ts with an edit.
  TestRepo::write_workspace_file(&dir, "a.ts", "export const one = 1;\n").unwrap();
  TestRepo::write_workspace_file(&dir, "b.ts", "export function f() {\n  return 2;\n}\n").unwrap();

  let h = treq_lib::core::line_history::line_history(&repo.repo_path, Some(ws.id), "b.ts", 1, 3)
    .expect("history");

  let titles: Vec<&str> = h.entries.iter().map(|e| e.title.as_str()).collect();
  assert_eq!(titles, ["Add a.ts", "Working copy"]);
  let last = h.entries.last().unwrap();
  assert_eq!(
    (last.place.path.as_str(), last.place.start, last.place.end),
    ("b.ts", 1, 3)
  );
  assert_eq!(h.entries[0].place.path, "a.ts");
}

#[test]
fn reads_a_deleted_file_up_to_the_last_commit_that_had_it() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo
    .create_workspace_with_commit(
      "feat/gone",
      "a.ts",
      "export const one = 1;\nexport const two = 2;\n",
      None,
    )
    .expect("workspace");
  let dir = repo.workspace_full_path(&ws);
  // Uncommitted: a.ts is deleted.
  std::fs::remove_file(std::path::Path::new(&dir).join("a.ts")).unwrap();

  let h =
    treq_lib::core::line_history::line_history(&repo.repo_path, Some(ws.id), "a.ts", 1, usize::MAX)
      .expect("history");

  let titles: Vec<&str> = h.entries.iter().map(|e| e.title.as_str()).collect();
  assert_eq!(titles, ["Add a.ts"]);
  let last = h.entries.last().unwrap();
  assert_eq!((last.place.start, last.place.end), (1, 2));
}
