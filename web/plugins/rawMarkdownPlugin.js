// @ts-check
const fs = require('fs');
const path = require('path');
const {skillPageTitle} = require('./skillsPlugin');
const {truncateDescription} = require('./skillPageContent');

const CONTENT_SOURCES = [
  {contentPath: 'docs', routeBasePath: 'docs'},
  {contentPath: 'learn', routeBasePath: 'learn'},
  {contentPath: 'compare', routeBasePath: 'compare'},
];

/**
 * @param {string} raw
 * @returns {Record<string, string>}
 */
function parseFrontMatter(raw) {
  const body = raw.match(/^---\n([\s\S]*?)\n---/)?.[1];
  if (body === undefined) return {};
  return Object.fromEntries(
    body
      .split('\n')
      .map((line) => line.match(/^(\w+):\s*(.*)$/))
      .filter((m) => m !== null)
      .map((m) => [m[1], (m[2] ?? '').replace(/^['"]|['"]$/g, '')]),
  );
}

/**
 * @param {string} raw
 * @returns {string}
 */
function normalizeMarkdown(raw) {
  return raw
    .replace(/^---[\s\S]*?---\n?/, '')
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(/\{\/\*[\s\S]*?\*\/\}/g, '')
    .replace(/<[\s\S]*?>/g, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** @typedef {{contentPath: string, routeBasePath: string}} ContentSource */
/** @typedef {{sourcePath: string, outputPath: string, content: string, title: string, description: string, section: string}} MarkdownPage */

/**
 * @param {ContentSource} source
 * @param {string} relativePath
 * @returns {string}
 */
function markdownOutputPath({routeBasePath}, relativePath) {
  const parsed = path.parse(relativePath);
  const withoutExtension = path.posix.join(parsed.dir, parsed.name);
  const routePath = parsed.name === 'index' ? parsed.dir : withoutExtension;
  const outputSegments = [routeBasePath, routePath].filter(Boolean);
  return `${path.posix.join(...outputSegments)}.md`;
}

/**
 * @param {string} siteDir
 * @param {ContentSource[]} [sources]
 * @returns {MarkdownPage[]}
 */
function collectMarkdownPages(siteDir, sources = CONTENT_SOURCES) {
  /** @type {MarkdownPage[]} */
  const pages = [];

  for (const source of sources) {
    const rootDir = path.join(siteDir, source.contentPath);
    if (!fs.existsSync(rootDir)) continue;

    /** @param {string} dir */
    function processDir(dir) {
      const entries = fs.readdirSync(dir, {withFileTypes: true});
      for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          processDir(fullPath);
          continue;
        }

        if (!entry.name.endsWith('.md') && !entry.name.endsWith('.mdx')) continue;

        const relativePath = path.relative(rootDir, fullPath).split(path.sep).join(path.posix.sep);
        const raw = fs.readFileSync(fullPath, 'utf8');
        const frontMatter = parseFrontMatter(raw);
        if (frontMatter.draft === 'true') continue;
        const content = normalizeMarkdown(raw);
        pages.push({
          sourcePath: path.relative(siteDir, fullPath).split(path.sep).join(path.posix.sep),
          outputPath: markdownOutputPath(source, relativePath),
          content,
          title: frontMatter.title || content.match(/^# (.+)$/m)?.[1] || path.parse(entry.name).name,
          description: frontMatter.description || '',
          section: source.routeBasePath,
        });
      }
    }

    processDir(rootDir);
  }

  return pages;
}

/** @typedef {{title: string, description: string, url: string}} SiteInfo */
/** @typedef {{title: string, path: string, description: string}} LinkEntry */

// "treq" also names a Python library, so llms.txt says which Treq this is.
const NOT_PYTHON_TREQ = 'Treq is not treq, the Python HTTP library built on Twisted.';

// Product pages are React pages, not markdown, so they are listed by hand.
// Descriptions match each page's meta description.
/** @type {LinkEntry[]} */
const PRODUCT_PAGES = [
  {title: 'Download', path: '/download/', description: 'Download Treq for macOS, Windows, Linux and Android. The desktop app is free and open source under Apache 2.0.'},
  {title: 'Pricing', path: '/pricing/', description: 'Treq pricing. The desktop app is free. Pro is $15 per user per month. Team is $199 per month for 5 members, then $8 per extra member.'},
  {title: 'Roadmap', path: '/roadmap/', description: 'Upcoming milestones for Treq'},
  {title: 'Changelog', path: '/changelog/', description: 'Release history for Treq'},
  {title: 'Skills Library', path: '/skills/', description: 'A searchable catalog of Agent Skills curated from Anthropic, OpenAI, Microsoft, Vercel, and other trusted sources.'},
  {title: 'Tools', path: '/tools/', description: 'Developer tools built by the Treq team.'},
];

/**
 * Skill pages that stay in search (skills-indexed.json). Every other skill
 * page renders noindex, so it stays out of llms.txt too.
 * @param {import('./skillsPlugin').Catalog} catalog
 * @param {string[]} indexedRoutes
 * @returns {LinkEntry[]}
 */
function indexedSkillLinks(catalog, indexedRoutes) {
  const indexed = new Set(indexedRoutes);
  return catalog.skills
    .filter((skill) => indexed.has(skill.route))
    .sort((a, b) => a.route.localeCompare(b.route))
    .map((skill) => ({
      title: skillPageTitle(skill, catalog.sources),
      path: `${skill.route}/`,
      description: truncateDescription(skill.description ?? ''),
    }));
}

/**
 * @param {string} heading
 * @param {LinkEntry[]} entries
 * @param {string} url
 */
function linkSection(heading, entries, url) {
  if (!entries.length) return '';
  const links = entries.map((e) => `- [${e.title}](${url}${e.path})${e.description ? `: ${e.description}` : ''}`);
  return `## ${heading}\n\n${links.join('\n')}\n`;
}

/**
 * @param {MarkdownPage[]} pages
 * @param {SiteInfo} site
 * @param {{product?: LinkEntry[], optional?: LinkEntry[]}} [extra] product pages, and the llms.txt "Optional" section (indexed skill pages)
 * @returns {string}
 */
function buildLlmsTxt(pages, {title, description, url}, {product = [], optional = []} = {}) {
  const sections = CONTENT_SOURCES.map(({routeBasePath}) => {
    const links = pages
      .filter((page) => page.section === routeBasePath)
      .sort((a, b) => a.outputPath.localeCompare(b.outputPath))
      .map((page) => {
        const suffix = page.description ? `: ${page.description}` : '';
        return `- [${page.title}](${url}/${page.outputPath})${suffix}`;
      });
    const heading = routeBasePath.charAt(0).toUpperCase() + routeBasePath.slice(1);
    return links.length ? `## ${heading}\n\n${links.join('\n')}\n` : '';
  });
  sections.push(linkSection('Product', product, url), linkSection('Optional', optional, url));
  return [`# ${title}\n\n> ${description}\n\n${NOT_PYTHON_TREQ}\n`, ...sections.filter(Boolean)].join('\n');
}

/**
 * Indexed skill pages, or none when the skills catalog was not generated.
 * @param {string} siteDir
 * @returns {LinkEntry[]}
 */
function loadIndexedSkillLinks(siteDir) {
  const catalogPath = path.join(siteDir, 'src', 'data', 'skills.json');
  if (!fs.existsSync(catalogPath)) return [];
  const catalog = JSON.parse(fs.readFileSync(catalogPath, 'utf8'));
  const {routes} = JSON.parse(fs.readFileSync(path.join(siteDir, 'skills-indexed.json'), 'utf8'));
  return indexedSkillLinks(catalog, routes);
}

/**
 * @param {MarkdownPage[]} pages
 * @param {SiteInfo} site
 * @returns {string}
 */
function buildLlmsFullTxt(pages, {title, description, url}) {
  const bodies = pages.map((page) => `---\nSource: ${url}/${page.outputPath}\n\n${page.content}\n`);
  return [`# ${title}\n\n> ${description}\n`, ...bodies].join('\n');
}

/** @typedef {{source: string, permalink: string}} DocRoute */

/**
 * The HTML file of each doc page that has a .md twin, and that twin's URL.
 * The twin's path comes from the source file, which a slug can differ from.
 * @param {MarkdownPage[]} pages
 * @param {DocRoute[]} docs
 * @param {string} url
 * @returns {{htmlPath: string, href: string}[]}
 */
function markdownAlternates(pages, docs, url) {
  const bySource = new Map(pages.map((page) => [page.sourcePath, page]));
  return docs.flatMap(({source, permalink}) => {
    const page = bySource.get(source.replace(/^@site\//, ''));
    if (!page) return [];
    const htmlPath = path.posix.join(permalink.replace(/^\/+/, ''), 'index.html');
    return [{htmlPath, href: `${url}/${page.outputPath}`}];
  });
}

/**
 * Points crawlers at the page's markdown so they need not run the JS bundles.
 * @param {string} html
 * @param {string} href
 * @returns {string}
 */
function addMarkdownAlternate(html, href) {
  const link = `<link rel="alternate" type="text/markdown" href="${href}">`;
  if (html.includes(link)) return html;
  return html.replace('</head>', `${link}</head>`);
}

/**
 * Every doc page the docs, Learn and Compare plugins built.
 * @param {import('@docusaurus/types').LoadedPlugin[]} plugins
 * @returns {DocRoute[]}
 */
function builtDocRoutes(plugins) {
  return plugins
    .filter((plugin) => plugin.name === 'docusaurus-plugin-content-docs')
    .flatMap((plugin) => {
      const content = /** @type {{loadedVersions?: {docs: DocRoute[]}[]}} */ (plugin.content);
      return (content?.loadedVersions ?? []).flatMap((version) => version.docs);
    });
}

/**
 * @param {import('@docusaurus/types').LoadContext} context
 * @returns {import('@docusaurus/types').Plugin<MarkdownPage[]>}
 */
function rawMarkdownPlugin(context) {
  return {
    name: 'raw-markdown-plugin',
    async loadContent() {
      return collectMarkdownPages(context.siteDir);
    },
    async contentLoaded({content, actions}) {
      actions.setGlobalData(
        Object.fromEntries(content.map((page) => [page.sourcePath, page.content])),
      );
    },
    async postBuild({outDir, content, plugins}) {
      for (const page of content) {
        const outputFile = path.join(outDir, page.outputPath);
        fs.mkdirSync(path.dirname(outputFile), {recursive: true});
        fs.writeFileSync(outputFile, `${page.content}\n`, 'utf8');
      }
      const {title, tagline, url} = context.siteConfig;
      for (const {htmlPath, href} of markdownAlternates(content, builtDocRoutes(plugins), url)) {
        const htmlFile = path.join(outDir, htmlPath);
        if (!fs.existsSync(htmlFile)) continue;
        fs.writeFileSync(htmlFile, addMarkdownAlternate(fs.readFileSync(htmlFile, 'utf8'), href), 'utf8');
      }
      const site = {title, description: tagline, url};
      fs.writeFileSync(
        path.join(outDir, 'llms.txt'),
        buildLlmsTxt(content, site, {product: PRODUCT_PAGES, optional: loadIndexedSkillLinks(context.siteDir)}),
        'utf8',
      );
      fs.writeFileSync(path.join(outDir, 'llms-full.txt'), buildLlmsFullTxt(content, site), 'utf8');
    },
  };
}

module.exports = rawMarkdownPlugin;
module.exports.normalizeMarkdown = normalizeMarkdown;
module.exports.markdownOutputPath = markdownOutputPath;
module.exports.collectMarkdownPages = collectMarkdownPages;
module.exports.buildLlmsTxt = buildLlmsTxt;
module.exports.buildLlmsFullTxt = buildLlmsFullTxt;
module.exports.PRODUCT_PAGES = PRODUCT_PAGES;
module.exports.NOT_PYTHON_TREQ = NOT_PYTHON_TREQ;
module.exports.indexedSkillLinks = indexedSkillLinks;
module.exports.markdownAlternates = markdownAlternates;
module.exports.addMarkdownAlternate = addMarkdownAlternate;
