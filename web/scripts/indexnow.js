// @ts-check
// Tells IndexNow (Bing, Yandex, Seznam, Naver...) which treq.dev pages a
// deploy changed. The deploy-web workflow runs it on pushes to main, after
// the production publish:
//   node scripts/indexnow.js <before-sha> <after-sha>
// It maps the content files changed between the two commits to their routes,
// keeps the routes in build/sitemap.xml (which drops noindex and app pages),
// and submits them. The key is public by design: IndexNow checks that
// https://treq.dev/<key>.txt holds it.
const fs = require('fs');
const path = require('path');
const {execFileSync} = require('child_process');
const {parseFrontMatter} = require('../plugins/frontMatter');

const INDEXNOW_KEY = 'f6ee22809e68ec0624a54c72dee8d1ff';
const ENDPOINT = 'https://api.indexnow.org/indexnow';
const CONTENT_DIRS = ['docs', 'learn', 'compare'];

/** @param {string} route */
const withSlash = (route) => (route.endsWith('/') ? route : `${route}/`);

/**
 * The route a changed file renders at, or null when it is not a page.
 * Follows Docusaurus' docs rules: index, README and a file named after its
 * folder are the folder's page, and a frontmatter slug replaces the path.
 * @param {string} siteDir the web/ directory
 * @param {string} file path relative to siteDir, with forward slashes
 * @returns {string | null}
 */
function routeForFile(siteDir, file) {
  const parsed = path.posix.parse(file);
  const [top, ...rest] = parsed.dir.split('/');
  const isMarkdown = parsed.ext === '.md' || parsed.ext === '.mdx';
  if (parsed.name.startsWith('_') || parsed.dir.split('/').some((dir) => dir.startsWith('_'))) return null;

  if (top && CONTENT_DIRS.includes(top) && isMarkdown) {
    const dir = rest.join('/');
    const isIndex = /^(index|readme)$/i.test(parsed.name) || parsed.name === path.posix.basename(dir);
    const fullPath = path.join(siteDir, file);
    const slug = fs.existsSync(fullPath) ? parseFrontMatter(fs.readFileSync(fullPath, 'utf8')).data.slug : undefined;
    let route;
    if (typeof slug === 'string' && slug.startsWith('/')) route = slug;
    else if (typeof slug === 'string') route = path.posix.join('/', dir, slug);
    else route = path.posix.join('/', dir, isIndex ? '' : parsed.name);
    return withSlash(path.posix.join('/', top, route));
  }

  if (file.startsWith('src/pages/') && /^\.(tsx|jsx|js|md|mdx)$/.test(parsed.ext) && !/\.(test|module)$/.test(parsed.name)) {
    const dir = parsed.dir.slice('src/pages'.length);
    return withSlash(path.posix.join('/', dir, parsed.name === 'index' ? '' : parsed.name));
  }

  if (parsed.dir === 'skill-authors' && parsed.ext === '.md') return `/skills/${parsed.name}/`;
  return null;
}

/**
 * @param {string} xml
 * @returns {Set<string>}
 */
function sitemapUrls(xml) {
  return new Set([...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1] ?? ''));
}

/**
 * @param {string} siteDir
 * @param {string[]} files changed files, relative to siteDir
 * @param {Set<string>} sitemap URLs in the built sitemap
 * @param {string} siteUrl e.g. https://treq.dev
 * @returns {string[]}
 */
function changedUrls(siteDir, files, sitemap, siteUrl) {
  const urls = new Set();
  for (const file of files) {
    const route = routeForFile(siteDir, file);
    if (route && sitemap.has(`${siteUrl}${route}`)) urls.add(`${siteUrl}${route}`);
  }
  return [...urls];
}

/**
 * @param {string} siteUrl
 * @param {string[]} urlList
 */
async function submit(siteUrl, urlList) {
  const {host} = new URL(siteUrl);
  const res = await fetch(ENDPOINT, {
    method: 'POST',
    headers: {'Content-Type': 'application/json; charset=utf-8'},
    body: JSON.stringify({host, key: INDEXNOW_KEY, keyLocation: `${siteUrl}/${INDEXNOW_KEY}.txt`, urlList}),
  });
  if (!res.ok) throw new Error(`IndexNow returned ${res.status}: ${await res.text()}`);
  return res.status;
}

async function main() {
  const [before, after = 'HEAD'] = process.argv.slice(2);
  if (!before || /^0+$/.test(before)) {
    console.log('[indexnow] no previous commit to diff against; nothing to submit');
    return;
  }
  const siteDir = path.join(__dirname, '..');
  const siteUrl = 'https://treq.dev';
  const files = execFileSync('git', ['diff', '--name-only', '--relative', '--diff-filter=d', before, after, '--', '.'], {
    cwd: siteDir,
    encoding: 'utf8',
  })
    .split('\n')
    .filter(Boolean);
  const sitemap = sitemapUrls(fs.readFileSync(path.join(siteDir, 'build', 'sitemap.xml'), 'utf8'));
  const urls = changedUrls(siteDir, files, sitemap, siteUrl);
  if (urls.length === 0) {
    console.log('[indexnow] no changed pages; nothing to submit');
    return;
  }
  const status = await submit(siteUrl, urls.slice(0, 10000));
  console.log(`[indexnow] submitted ${urls.length} URL(s), HTTP ${status}:\n${urls.join('\n')}`);
}

if (require.main === module) {
  main().catch((error) => {
    console.error(`[indexnow] ${error.message}`);
    process.exit(1);
  });
}

module.exports = {INDEXNOW_KEY, routeForFile, sitemapUrls, changedUrls};
