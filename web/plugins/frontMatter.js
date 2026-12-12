// @ts-check
const matter = require('gray-matter');

// gray-matter evals front matter that opens with `---js` or `---javascript`.
// SKILL.md files come from third-party repos, so every caller parses through
// here, which refuses those languages and leaves YAML (and JSON) as they were.
const refuse = () => {
  throw new Error('JavaScript front matter is not allowed');
};

/**
 * @param {string} raw
 * @returns {import('gray-matter').GrayMatterFile<string>}
 */
function parseFrontMatter(raw) {
  return matter(raw, {engines: {js: refuse, javascript: refuse}});
}

module.exports = {parseFrontMatter};
