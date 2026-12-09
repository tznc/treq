// @ts-check
const fs = require('fs');
const os = require('os');
const path = require('path');
const docDatesPlugin = require('./docDatesPlugin');

function fixtureSite() {
  const siteDir = fs.mkdtempSync(path.join(os.tmpdir(), 'doc-dates-'));
  /** @param {string} rel */
  const write = (rel) => {
    fs.mkdirSync(path.dirname(path.join(siteDir, rel)), {recursive: true});
    fs.writeFileSync(path.join(siteDir, rel), '# Page\n');
  };
  write('docs/intro.md');
  write('learn/git/rerere.mdx');
  write('compare/treq-vs-orca.mdx');
  write('compare/untracked.mdx');
  return siteDir;
}

test('maps each Learn and Compare source file to the date git first saw it', async () => {
  const siteDir = fixtureSite();
  /** @type {Record<string, number>} */
  const created = {
    [path.join(siteDir, 'learn/git/rerere.mdx')]: 1733011200000,
    [path.join(siteDir, 'compare/treq-vs-orca.mdx')]: 1735689600000,
    [path.join(siteDir, 'docs/intro.md')]: 1700000000000,
  };
  const vcs = {
    initialize: () => {},
    getFileLastUpdateInfo: async () => null,
    /** @param {string} file */
    getFileCreationInfo: async (file) => (created[file] ? {timestamp: created[file], author: 'a'} : null),
  };
  const context = /** @type {import('@docusaurus/types').LoadContext} */ (
    /** @type {unknown} */ ({siteDir, siteConfig: {future: {experimental_vcs: vcs}}})
  );
  const plugin = docDatesPlugin(context);
  expect(await plugin.loadContent?.()).toEqual({
    'learn/git/rerere.mdx': 1733011200000,
    'compare/treq-vs-orca.mdx': 1735689600000,
  });
});
