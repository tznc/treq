// @ts-check
const fs = require('fs');
const os = require('os');
const path = require('path');
const {
  buildAuthorPages,
  loadAuthorWriteups,
  skillPageTitle,
  skillPageProps,
  skillMarkdown,
  skillMarkdownTwins,
} = require('./skillsPlugin');

const wizard = {id: 'a', name: 'wizard', description: 'Wizard.', source: 'mattpocock', category: 'Engineering', route: '/skills/mattpocock/engineering/wizard', files: [{}]};
const chief = {id: 'b', name: 'chief-of-staff', description: null, source: 'mattpocock', category: 'In Progress', route: '/skills/mattpocock/in-progress/chief-of-staff', files: [{}]};
const catalog = {
  sources: [
    {id: 'mattpocock', name: 'Matt Pocock', url: 'https://github.com/mattpocock/skills', stars: 10},
    {id: 'empty', name: 'Empty', url: 'https://github.com/x/y', stars: 0},
  ],
  skills: [wizard, chief],
};

test('one author page per source with skills, sorted by name and without file lists', () => {
  const pages = buildAuthorPages(catalog);
  expect(pages.length).toBe(1);
  const [page] = pages;
  expect(page?.route).toBe('/skills/mattpocock');
  expect(page?.source).toEqual(catalog.sources[0]);
  expect(page?.skills.map((s) => s.name)).toEqual(['chief-of-staff', 'wizard']);
  expect(page?.skills.every((s) => !('files' in s))).toBeTruthy();
  expect(page?.writeup).toBeNull();
});

test('an author page carries its write-up when one exists', () => {
  const writeup = {description: 'Matt Pocock skills.', body: '## History\n\nText.'};
  const [page] = buildAuthorPages(catalog, {mattpocock: writeup});
  expect(page?.writeup).toEqual(writeup);
});

describe('loadAuthorWriteups', () => {
  test('reads each <id>.md into its description and body', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'writeups-'));
    fs.writeFileSync(path.join(dir, 'mattpocock.md'), '---\ndescription: "Matt Pocock skills."\n---\n\n## History\n\nText.\n');
    fs.writeFileSync(path.join(dir, 'notes.txt'), 'ignored');
    expect(loadAuthorWriteups(dir)).toEqual({
      mattpocock: {description: 'Matt Pocock skills.', body: '## History\n\nText.'},
    });
  });

  test('returns no write-ups when the folder is missing', () => {
    expect(loadAuthorWriteups(path.join(os.tmpdir(), 'no-such-writeups'))).toEqual({});
  });
});

describe('skillPageProps', () => {
  const mit = {...wizard, license: 'MIT', path: 'skills/engineering/wizard'};
  const pages = {
    [mit.id]: {body: '# Wizard', licenseUrl: 'https://github.com/mattpocock/skills/blob/main/LICENSE', manualOnly: true},
  };

  test('passes the SKILL.md body, author and generated content for a redistributable license', () => {
    const props = skillPageProps(mit, {...catalog, skills: [mit, chief]}, pages);
    expect(props.title).toBe('wizard Claude Code skill by Matt Pocock');
    expect(props.author).toBe('Matt Pocock');
    expect(props.authorRoute).toBe('/skills/mattpocock');
    expect(props.body).toBe('# Wizard');
    expect(props.licenseUrl).toBe('https://github.com/mattpocock/skills/blob/main/LICENSE');
    expect(props.manualOnly).toBe(true);
    expect(props.install?.folder).toBe('wizard');
    expect(props.install?.skillsCli).toBe('npx skills add mattpocock/skills --skill wizard');
    expect(props.related.map((s) => s.name)).toEqual(['chief-of-staff']);
    expect(props.metaDescription).toBe('Wizard.');
    expect(props.skill.files).toEqual(mit.files);
  });

  test('withholds the body when the license does not permit redistribution', () => {
    expect(skillPageProps({...mit, license: 'Custom'}, catalog, pages).body).toBeNull();
  });

  test('marks the page noindex unless its route is kept in search', () => {
    expect(skillPageProps(mit, catalog, pages, new Set([mit.route])).noindex).toBe(false);
    expect(skillPageProps(mit, catalog, pages, new Set()).noindex).toBe(true);
  });

  test('writes a meta description when the skill has none', () => {
    const props = skillPageProps(chief, catalog, {});
    expect(props.metaDescription).toBe(
      'chief-of-staff is an agent skill by Matt Pocock. Install it in Claude Code, Codex or Treq.',
    );
    expect(props.body).toBeNull();
    expect(props.manualOnly).toBe(false);
  });
});

test('skill page title names Claude Code and the author', () => {
  expect(skillPageTitle(wizard, catalog.sources)).toBe('wizard Claude Code skill by Matt Pocock');
  expect(skillPageTitle({...wizard, source: 'unknown'}, catalog.sources)).toBe('wizard Claude Code skill by unknown');
});

// Write-ups live in web/skill-authors, one per catalog source. A file whose
// name is not a source id would never render, so it fails here instead.
test('every committed author write-up names a source and has every section', () => {
  const writeups = loadAuthorWriteups(path.join(__dirname, '..', 'skill-authors'));
  const lock = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'skills.lock.json'), 'utf8'));
  const sections = ['History', 'Depth', 'Tooling', 'Community engagement', 'Utility for target workloads'];
  const problems = Object.entries(writeups).flatMap(([id, {description, body}]) => [
    ...(id in lock ? [] : [`${id}: not a source in skills.lock.json`]),
    ...(description && description.length <= 160 ? [] : [`${id}: description missing or over 160 characters`]),
    ...(JSON.stringify(body.match(/^## .+$/gm)) === JSON.stringify(sections.map((h) => `## ${h}`))
      ? []
      : [`${id}: sections must be ${sections.join(', ')}`]),
  ]);
  expect(problems).toEqual([]);
});

// web/skills-indexed.json lists the skill pages that stay in search. A route
// that is not in the catalog never matches a page, so it fails here instead.
test('every skill page kept in search is in the catalog', () => {
  const {routes} = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'skills-indexed.json'), 'utf8'));
  const catalogRoutes = new Set(require('../src/data/skills.json').skills.map((/** @type {{route: string}} */ s) => s.route));
  expect(routes.filter((/** @type {string} */ route) => !catalogRoutes.has(route))).toEqual([]);
  expect(new Set(routes).size).toBe(routes.length);
});

// Indexed skill pages get a .md twin for AI crawlers, with what the page shows.
describe('skill markdown twins', () => {
  const file = (/** @type {string} */ p, /** @type {number} */ size) => ({
    path: p,
    size,
    binary: false,
    githubUrl: `https://github.com/mattpocock/skills/blob/main/skills/engineering/wizard/${p}`,
    rawUrl: '',
  });
  const mit = {
    ...wizard,
    license: 'MIT',
    path: 'skills/engineering/wizard',
    url: 'https://github.com/mattpocock/skills/tree/main/skills/engineering/wizard',
    files: [file('SKILL.md', 512), file('scripts/run.sh', 2048)],
  };
  const twinCatalog = {...catalog, skills: [mit, chief]};
  const fence = (/** @type {string} */ body) => `\`\`\`bash\n${body}\n\`\`\``;

  test('holds the title, description, author and source, install steps and file list', () => {
    const md = skillMarkdown(skillPageProps(mit, twinCatalog, {}));
    expect(md).toMatch(/^# wizard Claude Code skill by Matt Pocock\n\nWizard\.\n/);
    expect(md).toContain(
      'By [Matt Pocock](https://treq.dev/skills/mattpocock/). Source: [mattpocock/skills](https://github.com/mattpocock/skills/tree/main/skills/engineering/wizard). License: MIT.',
    );
    expect(md).toContain('## Install wizard');
    expect(md).toContain('### In Treq\n\n1. [Download Treq](https://treq.dev/download/) and open it.\n');
    expect(md).toContain(`2. Choose **Open in Treq** on [the skill's page](https://treq.dev${mit.route}/).`);
    expect(md).toContain('3. To install it for one repository instead, open **Settings** and select the **Skills** tab.');
    expect(md).toContain('### Claude Code\n\nCopy the `wizard` folder into `.claude/skills/`');
    expect(md).toContain(fence(skillPageProps(mit, twinCatalog, {}).install?.claudeCode ?? 'missing'));
    expect(md).toContain('### Codex\n');
    expect(md).toContain(
      '## Files\n\n- [SKILL.md](https://github.com/mattpocock/skills/blob/main/skills/engineering/wizard/SKILL.md) (512 B)\n- [scripts/run.sh](https://github.com/mattpocock/skills/blob/main/skills/engineering/wizard/scripts/run.sh) (2.0 KB)\n',
    );
  });

  test('adds the npx skills add command when the page has one', () => {
    const props = skillPageProps(mit, twinCatalog, {});
    const install = props.install && {...props.install, skillsCli: 'npx skills add mattpocock/skills --skill wizard'};
    expect(skillMarkdown({...props, install})).toContain(fence('npx skills add mattpocock/skills --skill wizard'));
  });

  test('a proprietary skill shows no install steps or files, as on its page', () => {
    const md = skillMarkdown(skillPageProps({...mit, proprietary: true}, twinCatalog, {}));
    expect(md).not.toContain('## Install');
    expect(md).not.toContain('## Files');
  });

  test('only indexed skill pages get a twin, next to their HTML', () => {
    const twins = skillMarkdownTwins(twinCatalog, {}, new Set([mit.route]));
    expect(twins.map(({outputPath, htmlPath}) => ({outputPath, htmlPath}))).toEqual([
      {outputPath: 'skills/mattpocock/engineering/wizard.md', htmlPath: 'skills/mattpocock/engineering/wizard/index.html'},
    ]);
  });
});
