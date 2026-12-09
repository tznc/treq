// @ts-check
const jsonLdPlugin = require('./jsonLdPlugin');
const {NOT_PYTHON_TREQ} = require('./rawMarkdownPlugin');

const tagline = require('../docusaurus.config').default.tagline ?? '';
const context = /** @type {import('@docusaurus/types').LoadContext} */ (/** @type {unknown} */ ({siteConfig: {tagline}}));
const schemas = /** @type {{headTags: {innerHTML: string}[]}} */ (jsonLdPlugin(context).injectHtmlTags()).headTags.map((t) =>
  JSON.parse(t.innerHTML),
);
const website = schemas.find((s) => s['@type'] === 'WebSite');
const organization = schemas.find((s) => s['@type'] === 'Organization');

// "treq" is also a Python HTTP library. alternateName gives Google the names
// people search for this site by, for the site name shown in results.
test('WebSite lists the names people search for Treq by', () => {
  expect(website.alternateName).toEqual(['Treq AI', 'treq.dev']);
});

test('WebSite description matches the current positioning', () => {
  expect(website.description).toBe('Isolates each agent and rebases stacked PRs when the base moves');
});

// Same words as llms.txt, so search engines and AI answers read one story.
test('Organization says what Treq is and that it is not the Python treq library', () => {
  expect(organization.description).toBe(tagline);
  expect(organization.disambiguatingDescription).toBe(NOT_PYTHON_TREQ);
  expect(website.disambiguatingDescription).toBe(NOT_PYTHON_TREQ);
});
