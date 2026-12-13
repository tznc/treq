// @ts-check
const fs = require('fs');
const os = require('os');
const path = require('path');
const {
  collectMarkdownPages,
  buildLlmsTxt,
  buildLlmsFullTxt,
  PRODUCT_PAGES,
  markdownAlternates,
  addMarkdownAlternate,
} = require('./rawMarkdownPlugin');

function fixtureSite() {
  const siteDir = fs.mkdtempSync(path.join(os.tmpdir(), 'llms-'));
  /** @param {string} rel @param {string} body */
  const write = (rel, body) => {
    fs.mkdirSync(path.dirname(path.join(siteDir, rel)), {recursive: true});
    fs.writeFileSync(path.join(siteDir, rel), body);
  };
  write('docs/intro.md', '---\ndescription: Docs intro.\n---\n\n# Overview\n\nBody A');
  write('learn/git/rerere.mdx', '---\ndescription: Reuse resolutions.\n---\n\n# Git rerere\n\nBody B');
  write('learn/draft.md', '---\ndraft: true\n---\n\n# Draft\n');
  write('compare/treq-vs-orca.mdx', '# Treq vs Orca\n\nBody C');
  return siteDir;
}

test('collects title, description and url from docs, learn and compare', () => {
  const pages = collectMarkdownPages(fixtureSite());
  const rerere = pages.find((p) => p.outputPath === 'learn/git/rerere.md');
  expect({title: rerere?.title, description: rerere?.description, section: rerere?.section}).toEqual({title: 'Git rerere', description: 'Reuse resolutions.', section: 'learn'});
  expect(pages.some((p) => p.outputPath === 'compare/treq-vs-orca.md')).toBeTruthy();
  expect(!pages.some((p) => p.outputPath === 'learn/draft.md')).toBeTruthy();
});

test('llms.txt links every page under its section', () => {
  const txt = buildLlmsTxt(collectMarkdownPages(fixtureSite()), {
    title: 'Treq',
    description: 'Tagline',
    url: 'https://treq.dev',
  });
  expect(txt).toMatch(/^# Treq\n\n> Tagline\n/);
  expect(txt).toMatch(/## Learn\n\n- \[Git rerere\]\(https:\/\/treq\.dev\/learn\/git\/rerere\.md\): Reuse resolutions\./);
  expect(txt).toMatch(/## Compare\n\n- \[Treq vs Orca\]\(https:\/\/treq\.dev\/compare\/treq-vs-orca\.md\)\n/);
});

test('llms.txt tells Treq apart from the Python treq library', () => {
  const txt = buildLlmsTxt([], {title: 'Treq', description: 'Summary', url: 'https://treq.dev'});
  expect(txt).toMatch(/^# Treq\n\n> Summary\n\nTreq is not treq, the Python HTTP library built on Twisted\.\n/);
});

// The tagline is the llms.txt summary and the homepage meta description.
test('the site tagline says what Treq is and fits a meta description', () => {
  const tagline = require('../docusaurus.config').default.tagline ?? '';
  expect(tagline).toMatch(/^Treq is a free, open-source desktop app for macOS, Windows and Linux\. /);
  expect(tagline.length).toBeLessThanOrEqual(160);
});

test('llms-full.txt inlines page content', () => {
  const txt = buildLlmsFullTxt(collectMarkdownPages(fixtureSite()), {
    title: 'Treq',
    description: 'Tagline',
    url: 'https://treq.dev',
  });
  for (const body of ['Body A', 'Body B', 'Body C']) expect(txt.includes(body)).toBeTruthy();
});

// What Treq is comes first; the docs come last.
test('llms.txt lists Product, Compare, Learn, then Docs, and no skills', () => {
  const txt = buildLlmsTxt(collectMarkdownPages(fixtureSite()), {title: 'Treq', description: 'Tagline', url: 'https://treq.dev'}, {
    product: PRODUCT_PAGES,
  });
  expect(txt).toMatch(/## Product\n\n- \[Download\]\(https:\/\/treq\.dev\/download\/\): [^\n]+\n- \[Pricing\]\(https:\/\/treq\.dev\/pricing\/\): /);
  expect([...txt.matchAll(/^## (.+)$/gm)].map((m) => m[1])).toEqual(['Product', 'Compare', 'Learn', 'Docs']);
});

test('llms-full.txt is served noindex, as a generated dump of pages indexed elsewhere', () => {
  const headers = fs.readFileSync(path.join(__dirname, '..', 'static', '_headers'), 'utf8');
  expect(headers).toMatch(/^\/llms-full\.txt\n {2}X-Robots-Tag: noindex$/m);
});

// A slug can move a page away from its file path, so the link follows the
// doc's permalink to the HTML and its source file to the .md twin.
test('markdownAlternates pairs each doc page with the .md file emitted for it', () => {
  const pages = collectMarkdownPages(fixtureSite());
  const docs = [
    {source: '@site/docs/intro.md', permalink: '/docs/'},
    {source: '@site/learn/git/rerere.mdx', permalink: '/learn/rerere/'},
    {source: '@site/learn/draft.md', permalink: '/learn/draft/'},
  ];
  expect(markdownAlternates(pages, docs, 'https://treq.dev')).toEqual([
    {htmlPath: 'docs/index.html', href: 'https://treq.dev/docs/intro.md'},
    {htmlPath: 'learn/rerere/index.html', href: 'https://treq.dev/learn/git/rerere.md'},
  ]);
});

test('addMarkdownAlternate puts one markdown alternate link in the head', () => {
  const href = 'https://treq.dev/docs/intro.md';
  const once = addMarkdownAlternate('<html><head><title>T</title></head><body></body></html>', href);
  expect(once).toBe(
    `<html><head><title>T</title><link rel="alternate" type="text/markdown" href="${href}"></head><body></body></html>`,
  );
  expect(addMarkdownAlternate(once, href)).toBe(once);
});
