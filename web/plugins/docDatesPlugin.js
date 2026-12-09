// @ts-check
const path = require('path');
const {collectMarkdownPages} = require('./rawMarkdownPlugin');

// Learn and Compare pages carry datePublished in their JSON-LD. Docusaurus
// reads only the last-update date, so this reads the date git first saw each
// file, through the same VCS hooks Docusaurus uses.
const SOURCES = [
  {contentPath: 'learn', routeBasePath: 'learn'},
  {contentPath: 'compare', routeBasePath: 'compare'},
];

/**
 * @param {import('@docusaurus/types').LoadContext} context
 * @returns {import('@docusaurus/types').Plugin<Record<string, number>>}
 */
module.exports = function docDatesPlugin(context) {
  return {
    name: 'doc-dates-plugin',
    async loadContent() {
      const vcs = context.siteConfig.future.experimental_vcs;
      const pages = collectMarkdownPages(context.siteDir, SOURCES);
      const entries = await Promise.all(
        pages.map(async ({sourcePath}) => {
          const created = await vcs.getFileCreationInfo(path.join(context.siteDir, sourcePath));
          return created ? [[sourcePath, created.timestamp]] : [];
        }),
      );
      return Object.fromEntries(entries.flat());
    },
    async contentLoaded({content, actions}) {
      // Keyed by source path relative to the site, e.g. learn/git/rerere.mdx.
      actions.setGlobalData(content);
    },
  };
};
