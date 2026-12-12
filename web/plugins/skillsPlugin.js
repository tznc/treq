// @ts-check
const fs = require('fs');
const path = require('path');
const {parseFrontMatter} = require('./frontMatter');
const {canRedistribute, truncateDescription, relatedSkills, installCommands, skillsAddCommand, triggerClause} = require('./skillPageContent');

// Registers one static route per catalogued skill (e.g. /skills/anthropic/pdf),
// rendering a shared SkillDetailPage component with that skill's data as props.
// This is the standard Docusaurus pattern for turning a data file into many
// pages without hand-writing one file per route.
/** @typedef {{id: string, name: string, url: string, stars?: number | null}} Source */
/** @typedef {{id: string, name: string, description: string | null, source: string, category: string | null, route: string, url?: string, path?: string, license?: string | null, proprietary?: boolean, files?: unknown[]}} Skill */
/** @typedef {{sources: Source[], skills: Skill[]}} Catalog */
/** @typedef {Record<string, {body: string | null, licenseUrl: string | null, manualOnly: boolean}>} SkillPages */
/** @typedef {Record<string, {description: string, body: string}>} AuthorWriteups */

/**
 * Reads the hand-written review of each source from `<dir>/<id>.md`: a meta
 * description in the frontmatter and a markdown body that renders above the
 * author page's skill list.
 * @param {string} dir
 * @returns {AuthorWriteups}
 */
function loadAuthorWriteups(dir) {
  if (!fs.existsSync(dir)) return {};
  /** @type {AuthorWriteups} */
  const writeups = {};
  for (const file of fs.readdirSync(dir).filter((f) => f.endsWith('.md'))) {
    const {data, content} = parseFrontMatter(fs.readFileSync(path.join(dir, file), 'utf8'));
    writeups[path.basename(file, '.md')] = {description: data.description, body: content.trim()};
  }
  return writeups;
}

/**
 * Author pages (e.g. /skills/mattpocock) list one source's skills. People
 * search skills by author name, so each author gets a page of its own.
 * @param {Catalog} catalog
 * @param {AuthorWriteups} [writeups]
 */
function buildAuthorPages(catalog, writeups = {}) {
  return catalog.sources
    .map((source) => ({
      route: `/skills/${source.id}`,
      source,
      writeup: writeups[source.id] ?? null,
      skills: catalog.skills
        .filter((skill) => skill.source === source.id)
        .map(({files, ...rest}) => rest)
        .sort((a, b) => a.name.localeCompare(b.name)),
    }))
    .filter((page) => page.skills.length > 0);
}

/**
 * @param {Skill} skill
 * @param {Source[]} sources
 */
function skillPageTitle(skill, sources) {
  const author = sources.find((source) => source.id === skill.source)?.name ?? skill.source;
  return `${skill.name} Claude Code skill by ${author}`;
}

/**
 * Props for one skill page. The SKILL.md body is passed only when the skill's
 * license permits redistribution, so the page renders it into static HTML
 * with credit to the author.
 * @param {Skill} skill
 * @param {Catalog} catalog
 * @param {SkillPages} pages SKILL.md bodies and frontmatter flags, by skill id
 * @param {Set<string>} [indexed] routes kept in search (skills-indexed.json); every other skill page is noindex
 */
function skillPageProps(skill, catalog, pages, indexed = new Set()) {
  const source = catalog.sources.find((s) => s.id === skill.source);
  const author = source?.name ?? skill.source;
  const page = pages[skill.id];
  return {
    skill,
    title: skillPageTitle(skill, catalog.sources),
    metaDescription: skill.description
      ? truncateDescription(skill.description)
      : truncateDescription(`${skill.name} is an agent skill by ${author}. Install it in Claude Code, Codex or Treq.`),
    author,
    authorRoute: source ? `/skills/${source.id}` : null,
    body: page && canRedistribute(skill.license) ? page.body : null,
    licenseUrl: page?.licenseUrl ?? null,
    manualOnly: page?.manualOnly ?? false,
    trigger: triggerClause(skill.description),
    install:
      source && skill.path
        ? {...installCommands({path: skill.path}, source), skillsCli: skillsAddCommand(skill, source, catalog.skills)}
        : null,
    related: relatedSkills(skill, catalog.skills, catalog.sources),
    noindex: !indexed.has(skill.route),
  };
}

const SITE_URL = 'https://treq.dev';

/** @param {number} bytes Same format as formatBytes in SkillDetailPage/utils.ts. */
function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** @param {string} commands */
const bash = (commands) => `\`\`\`bash\n${commands}\n\`\`\``;

/**
 * A skill page as markdown, for AI crawlers: the title, description, author
 * and source, the install steps and the file list, as SkillPageSections shows them.
 * @param {ReturnType<typeof skillPageProps> & {install: {skillsCli?: string} | null}} props
 */
function skillMarkdown({skill, title, metaDescription, author, authorRoute, install}) {
  const {name, url, license} = /** @type {Skill & {url: string}} */ (skill);
  const files = /** @type {{path: string, size: number, githubUrl: string}[]} */ (skill.files ?? []);
  const repoUrl = url.split('/tree/')[0] ?? url;
  const by = authorRoute ? `[${author}](${SITE_URL}${authorRoute}/)` : author;
  const parts = [
    `# ${title}`,
    skill.description ?? metaDescription,
    `By ${by}. Source: [${repoUrl.replace('https://github.com/', '')}](${url}).${license ? ` License: ${license}.` : ''}`,
  ];
  if (!skill.proprietary && install) {
    parts.push(
      `## Install ${name}`,
      '### In Treq',
      [
        `1. [Download Treq](${SITE_URL}/download/) and open it.`,
        `2. Choose **Open in Treq** on [the skill's page](${SITE_URL}${skill.route}/). Treq opens Settings and asks whether to install ${name} for all agents. Confirm, and every repository on this machine can use it.`,
        `3. To install it for one repository instead, open **Settings** and select the **Skills** tab. The tab appears when **Skills installation** is on under Settings → Feature Preview. Search for ${name}, choose **Install…**, then **Install for repository**. Treq writes it under \`.treq/skills/\`.`,
      ].join('\n'),
      `When the catalog lists a checksum, Treq refuses a download that does not match it. Each new workspace gets a copy in \`.claude/skills/\` and \`.agents/skills/\`, so Claude Code and Codex both find it. See [Installing Skills from the Library](${SITE_URL}/docs/how-to/installing-skills/).`,
      ...(install.skillsCli
        ? ['### With the skills CLI', 'Run it in your project, or add `-g` to install for every project.', bash(install.skillsCli)]
        : []),
      '### Claude Code',
      `Copy the \`${install.folder}\` folder into \`.claude/skills/\` in your project. To use it in every project, copy it into \`~/.claude/skills/\` instead.`,
      bash(install.claudeCode),
      '### Codex',
      `Codex reads skills from \`.agents/skills/\` in your repository, and from \`~/.agents/skills/\` for every repository. It detects new skills on its own. Restart Codex if ${name} does not appear.`,
      bash(install.codex),
    );
  }
  if (!skill.proprietary && files.length) {
    parts.push('## Files', files.map((f) => `- [${f.path}](${f.githubUrl}) (${formatBytes(f.size)})`).join('\n'));
  }
  return `${parts.join('\n\n')}\n`;
}

/**
 * The .md twin of each indexed skill page, and the page's HTML file. Noindex
 * pages get none.
 * @param {Catalog} catalog
 * @param {SkillPages} pages
 * @param {Set<string>} indexed
 */
function skillMarkdownTwins(catalog, pages, indexed) {
  return catalog.skills
    .filter((skill) => indexed.has(skill.route))
    .map((skill) => {
      const route = skill.route.replace(/^\/+|\/+$/g, '');
      return {
        outputPath: `${route}.md`,
        htmlPath: `${route}/index.html`,
        content: skillMarkdown(skillPageProps(skill, catalog, pages, indexed)),
      };
    });
}

/**
 * @param {import('@docusaurus/types').LoadContext} context
 * @returns {import('@docusaurus/types').Plugin<Catalog & {pages: SkillPages, writeups: AuthorWriteups, indexed: string[]}>}
 */
function skillsPlugin(context) {
  return {
    name: 'skills-plugin',
    async loadContent() {
      const dataDir = path.join(context.siteDir, 'src', 'data');
      const catalogPath = path.join(dataDir, 'skills.json');
      if (!fs.existsSync(catalogPath)) return {sources: [], skills: [], pages: {}, writeups: {}, indexed: []};
      const catalog = JSON.parse(fs.readFileSync(catalogPath, 'utf8'));
      const pagesPath = path.join(dataDir, 'skill-pages.json');
      const pages = fs.existsSync(pagesPath) ? JSON.parse(fs.readFileSync(pagesPath, 'utf8')) : {};
      const staticDir = path.join(context.siteDir, 'static', 'skills');
      fs.mkdirSync(staticDir, { recursive: true });
      fs.copyFileSync(catalogPath, path.join(staticDir, 'catalog.json'));
      const writeups = loadAuthorWriteups(path.join(context.siteDir, 'skill-authors'));
      const {routes: indexed} = JSON.parse(fs.readFileSync(path.join(context.siteDir, 'skills-indexed.json'), 'utf8'));
      return {...catalog, pages, writeups, indexed};
    },
    async contentLoaded({ content: {pages, writeups, indexed, ...catalog}, actions }) {
      const indexedRoutes = new Set(indexed);
      for (const skill of catalog.skills) {
        actions.addRoute({
          path: skill.route,
          component: '@site/src/components/SkillDetailPage/index.tsx',
          exact: true,
          props: skillPageProps(skill, catalog, pages, indexedRoutes),
        });
      }
      for (const page of buildAuthorPages(catalog, writeups)) {
        actions.addRoute({
          path: page.route,
          component: '@site/src/components/SkillAuthorPage/index.tsx',
          exact: true,
          props: { source: page.source, skills: page.skills, writeup: page.writeup },
        });
      }
    },
    async postBuild({outDir, content: {pages, writeups, indexed, ...catalog}}) {
      // Required here: rawMarkdownPlugin requires this module at load time.
      const {addMarkdownAlternate} = require('./rawMarkdownPlugin');
      for (const {outputPath, htmlPath, content} of skillMarkdownTwins(catalog, pages, new Set(indexed))) {
        const htmlFile = path.join(outDir, htmlPath);
        if (!fs.existsSync(htmlFile)) continue;
        fs.writeFileSync(path.join(outDir, outputPath), content, 'utf8');
        fs.writeFileSync(htmlFile, addMarkdownAlternate(fs.readFileSync(htmlFile, 'utf8'), `${SITE_URL}/${outputPath}`), 'utf8');
      }
    },
  };
}

module.exports = skillsPlugin;
module.exports.buildAuthorPages = buildAuthorPages;
module.exports.loadAuthorWriteups = loadAuthorWriteups;
module.exports.skillPageTitle = skillPageTitle;
module.exports.skillPageTitle = skillPageTitle;
module.exports.skillPageProps = skillPageProps;
module.exports.skillMarkdown = skillMarkdown;
module.exports.skillMarkdownTwins = skillMarkdownTwins;
