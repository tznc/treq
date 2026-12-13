// @ts-check
const {NOT_PYTHON_TREQ} = require('./rawMarkdownPlugin');

const SITE_URL = 'https://treq.dev';

// "treq" also names a Python HTTP library. The Organization's description and
// disambiguatingDescription use the same words as llms.txt: the site tagline,
// then the line that sets the two apart.
/** @param {import('@docusaurus/types').LoadContext} context */
module.exports = function jsonLdPlugin(context) {
  return {
    name: 'json-ld-plugin',
    injectHtmlTags() {
      return {
        headTags: [
          {
            tagName: 'script',
            attributes: {type: 'application/ld+json'},
            innerHTML: JSON.stringify({
              '@context': 'https://schema.org',
              '@type': 'WebSite',
              name: 'Treq',
              alternateName: ['Treq AI', 'treq.dev'],
              url: SITE_URL,
              description: 'Isolates each agent and rebases stacked PRs when the base moves',
              disambiguatingDescription: NOT_PYTHON_TREQ,
              potentialAction: {
                '@type': 'SearchAction',
                target: {
                  '@type': 'EntryPoint',
                  urlTemplate: `${SITE_URL}/search?q={search_term_string}`,
                },
                'query-input': 'required name=search_term_string',
              },
            }),
          },
          {
            tagName: 'script',
            attributes: {type: 'application/ld+json'},
            innerHTML: JSON.stringify({
              '@context': 'https://schema.org',
              '@type': 'Organization',
              '@id': `${SITE_URL}/#organization`,
              name: 'Treq',
              url: SITE_URL,
              logo: `${SITE_URL}/img/favicon.svg`,
              description: context.siteConfig.tagline,
              disambiguatingDescription: NOT_PYTHON_TREQ,
              sameAs: ['https://github.com/tznc/treq'],
            }),
          },
        ],
      };
    },
  };
};
