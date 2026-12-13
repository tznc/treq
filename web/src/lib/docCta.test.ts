import {showDocDownloadCTA} from './docCta';

test('shows on Learn and Compare articles', () => {
  expect(showDocDownloadCTA('/learn/concepts/git-worktrees/', {})).toBe(true);
  expect(showDocDownloadCTA('/compare/treq-vs-conductor/', {})).toBe(true);
});

test('hides on docs, skills and other pages', () => {
  expect(showDocDownloadCTA('/docs/how-to/installing-skills/', {})).toBe(false);
  expect(showDocDownloadCTA('/skills/foo/', {})).toBe(false);
  expect(showDocDownloadCTA('/learning/x/', {})).toBe(false);
  expect(showDocDownloadCTA('/', {})).toBe(false);
});

test('hides when the page renders its own DownloadCTA', () => {
  expect(showDocDownloadCTA('/learn/concepts/git-worktrees/', {hide_download_cta: true})).toBe(false);
});
