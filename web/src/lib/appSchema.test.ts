import {SOFTWARE_APP_SCHEMA} from './appSchema';

const jsonLdPlugin = require('../../plugins/jsonLdPlugin');

const organization = jsonLdPlugin({siteConfig: {tagline: 'Treq'}})
  .injectHtmlTags()
  .headTags.map((t: {innerHTML: string}) => JSON.parse(t.innerHTML))
  .find((s: {'@type': string}) => s['@type'] === 'Organization');

// Linking the app to the site-wide Organization node by @id tells Google the
// app, the site and the GitHub profile are one entity, for brand queries.
test('the desktop app names the site Organization as publisher', () => {
  expect(organization['@id']).toBe('https://treq.dev/#organization');
  expect(SOFTWARE_APP_SCHEMA.publisher).toEqual({'@id': organization['@id']});
});

test('the desktop app lists the desktop platforms and the free tier', () => {
  expect(SOFTWARE_APP_SCHEMA.operatingSystem).toEqual(['macOS', 'Windows', 'Linux']);
  expect(SOFTWARE_APP_SCHEMA.offers).toEqual({'@type': 'Offer', price: '0', priceCurrency: 'USD'});
});
