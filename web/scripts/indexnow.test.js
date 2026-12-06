// @ts-check
const fs = require('fs');
const os = require('os');
const path = require('path');
const {routeForFile, changedUrls, sitemapUrls, INDEXNOW_KEY} = require('./indexnow');

/** @param {Record<string, string>} files */
function fixtureSite(files) {
  const siteDir = fs.mkdtempSync(path.join(os.tmpdir(), 'indexnow-'));
  for (const [rel, body] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(siteDir, rel)), {recursive: true});
    fs.writeFileSync(path.join(siteDir, rel), body);
  }
  return siteDir;
}

test('maps docs, learn and compare files to their routes', () => {
  const siteDir = fixtureSite({
    'docs/concepts/workspaces.md': '# Workspaces',
    'docs/guides/index.mdx': '# Guides',
    'learn/answers/agents/agents.md': '# Agents',
    'compare/treq-vs-orca.mdx': '# Treq vs Orca',
  });
  expect(routeForFile(siteDir, 'docs/concepts/workspaces.md')).toBe('/docs/concepts/workspaces/');
  expect(routeForFile(siteDir, 'docs/guides/index.mdx')).toBe('/docs/guides/');
  // A doc named after its folder is the category index.
  expect(routeForFile(siteDir, 'learn/answers/agents/agents.md')).toBe('/learn/answers/agents/');
  expect(routeForFile(siteDir, 'compare/treq-vs-orca.mdx')).toBe('/compare/treq-vs-orca/');
});

test('follows absolute and relative slugs in frontmatter', () => {
  const siteDir = fixtureSite({
    'docs/intro.md': '---\nslug: /\n---\n# Intro',
    'learn/concepts/git/git-worktrees-for-ai.mdx': '---\nslug: /git-worktrees-for-ai\n---\n',
    'learn/guides/x.md': '---\nslug: renamed\n---\n',
  });
  expect(routeForFile(siteDir, 'docs/intro.md')).toBe('/docs/');
  expect(routeForFile(siteDir, 'learn/concepts/git/git-worktrees-for-ai.mdx')).toBe('/learn/git-worktrees-for-ai/');
  expect(routeForFile(siteDir, 'learn/guides/x.md')).toBe('/learn/guides/renamed/');
});

test('maps pages and skill author write-ups, and skips files that are not routes', () => {
  const siteDir = fixtureSite({});
  expect(routeForFile(siteDir, 'src/pages/pricing.tsx')).toBe('/pricing/');
  expect(routeForFile(siteDir, 'src/pages/roadmap.mdx')).toBe('/roadmap/');
  expect(routeForFile(siteDir, 'src/pages/tools/index.tsx')).toBe('/tools/');
  expect(routeForFile(siteDir, 'src/pages/index.tsx')).toBe('/');
  expect(routeForFile(siteDir, 'skill-authors/mattpocock.md')).toBe('/skills/mattpocock/');
  expect(routeForFile(siteDir, 'src/pages/tools/_graph-shared.ts')).toBeNull();
  expect(routeForFile(siteDir, 'src/pages/pricing.module.css')).toBeNull();
  expect(routeForFile(siteDir, 'src/components/Hero.tsx')).toBeNull();
  expect(routeForFile(siteDir, 'docs/_partial.mdx')).toBeNull();
  expect(routeForFile(siteDir, 'static/img/logo.png')).toBeNull();
});

test('changedUrls keeps only URLs in the sitemap, once each', () => {
  const siteDir = fixtureSite({'docs/a.md': '# A', 'docs/b.md': '# B'});
  const sitemap = new Set(['https://treq.dev/docs/a/', 'https://treq.dev/pricing/']);
  const urls = changedUrls(siteDir, ['docs/a.md', 'docs/b.md', 'src/pages/pricing.tsx', 'src/pages/pricing.module.css', 'src/pages/dashboard.tsx'], sitemap, 'https://treq.dev');
  expect(urls).toEqual(['https://treq.dev/docs/a/', 'https://treq.dev/pricing/']);
});

test('sitemapUrls reads every <loc>', () => {
  const xml = '<urlset><url><loc>https://treq.dev/</loc></url><url><loc>https://treq.dev/docs/</loc></url></urlset>';
  expect([...sitemapUrls(xml)]).toEqual(['https://treq.dev/', 'https://treq.dev/docs/']);
});

test('the key file in static/ holds the key', () => {
  expect(INDEXNOW_KEY).toMatch(/^[0-9a-f]{32}$/);
  const keyFile = path.join(__dirname, '..', 'static', `${INDEXNOW_KEY}.txt`);
  expect(fs.readFileSync(keyFile, 'utf8').trim()).toBe(INDEXNOW_KEY);
});
