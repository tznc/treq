// @ts-check
const fs = require('fs');
const path = require('path');
const {parseFrontMatter} = require('./frontMatter');

const g = /** @type {Record<string, unknown>} */ (globalThis);
afterEach(() => {
  delete g.pwned;
});

test.each(['js', 'javascript', 'JavaScript', ' js'])('refuses ---%s front matter without running it', (lang) => {
  const raw = `---${lang}\n(globalThis.pwned = true, {name: 'x', description: 'y'})\n---\nbody\n`;
  expect(() => parseFrontMatter(raw)).toThrow();
  expect(g.pwned).toBeUndefined();
});

test('parses YAML front matter', () => {
  const {data, content} = parseFrontMatter('---\nname: pdf\ndescription: Read PDFs\n---\nBody\n');
  expect(data).toEqual({name: 'pdf', description: 'Read PDFs'});
  expect(content).toBe('Body\n');
});

test('no web script or plugin calls gray-matter directly', () => {
  const webRoot = path.join(__dirname, '..');
  const offenders = ['scripts', 'plugins', 'src']
    .flatMap((dir) => fs.readdirSync(path.join(webRoot, dir), {recursive: true, encoding: 'utf8'}).map((f) => path.join(dir, f)))
    .filter((f) => /\.(c|m)?[jt]sx?$/.test(f) && f !== path.join('plugins', 'frontMatter.js'))
    .filter((f) => /['"]gray-matter['"]/.test(fs.readFileSync(path.join(webRoot, f), 'utf8')));
  expect(offenders).toEqual([]);
});
