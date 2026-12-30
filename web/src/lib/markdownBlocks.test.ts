import {renderMarkdownBlocks} from './markdownBlocks';

const html = (md: string) => renderMarkdownBlocks(md).map((b) => b.html).join('\n');

test('a code fence language cannot break out of the class attribute', () => {
  const out = html('```"><img src=x onerror=alert(1)>\ncode\n```');
  expect(out).not.toContain('<img');
  expect(out).toMatch(/^<pre><code class="language-[\w+-]*">code<\/code><\/pre>$/);
});

test('a code fence language is kept', () => {
  expect(html('```ts\nlet x\n```')).toBe('<pre><code class="language-ts">let x</code></pre>');
});

test('a link target cannot break out of the href attribute', () => {
  const out = html(`[x](x" onmouseover="alert(1))`);
  expect(out).not.toContain('" onmouseover');
  expect(out).not.toContain("' onmouseover");
});

test.each([
  'javascript:alert(1)',
  'JaVaScRiPt:alert(1)',
  ' javascript:alert(1)',
  'java\tscript:alert(1)',
  'data:text/html,<script>alert(1)</script>',
  'vbscript:msgbox(1)',
])('a %j link gets no href', (target) => {
  const out = html(`[click](${target})`);
  expect(out).not.toContain('href');
  expect(out).toContain('click');
});

test.each(['https://treq.dev/docs', 'http://example.com', 'mailto:a@example.com', '/docs/x', '#install', 'guide.md'])(
  'a %s link keeps its href',
  (target) => {
    expect(html(`[go](${target})`)).toBe(`<p><a href="${target}" target="_blank" rel="noopener noreferrer">go</a></p>`);
  },
);

test('quotes in text are escaped', () => {
  expect(html(`say "hi" it's`)).toBe('<p>say &quot;hi&quot; it&#39;s</p>');
});
