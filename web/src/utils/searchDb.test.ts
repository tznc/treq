import initSqlJs from 'sql.js';
import {execSearch} from './searchDb';

async function dbWith(rows: [string, string, string][]) {
  const SQL = await initSqlJs();
  const db = new SQL.Database();
  db.run('CREATE VIRTUAL TABLE docs_fts USING fts4(title, body, url)');
  for (const row of rows) db.run('INSERT INTO docs_fts(title, body, url) VALUES (?, ?, ?)', row);
  return db;
}

test('stored HTML in titles and bodies comes back escaped, with matches still marked', async () => {
  const db = await dbWith([
    ['react <img src=x onerror=alert(1)>', 'Write React tests <script>alert(2)</script> & "more"', '/skills?q=react'],
  ]);
  const [result] = execSearch(db, 'react');
  expect(result?.title).toBe('<mark>react</mark> &lt;img src=x onerror=alert(1)&gt;');
  expect(result?.excerpt).toBe('Write <mark>React</mark> tests &lt;script&gt;alert(2)&lt;/script&gt; &amp; &quot;more&quot;');
});

test('a literal <mark> in stored text is escaped too', async () => {
  const db = await dbWith([['guide', 'see <mark onclick=alert(1)>this</mark>', '/docs/guide']]);
  const [result] = execSearch(db, 'guide');
  expect(result?.excerpt).not.toContain('<mark onclick');
  expect(result?.excerpt).toContain('&lt;mark onclick=alert(1)&gt;');
});
