// Renders markdown for the annotator's preview: one HTML block per source
// line, so each line can be annotated. The HTML is set with innerHTML.

export interface MdBlock {
  lineStart: number;
  lineEnd: number;
  html: string;
}

function esc(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

// Links may only go to http(s), mailto or a relative URL (no scheme before
// the first /, ? or #). Others, such as javascript:, render as plain text.
function link(_match: string, text: string, href: string): string {
  if (!/^(https?:|mailto:)/i.test(href) && /^[^/?#]*:/.test(href)) return text;
  return `<a href="${href}" target="_blank" rel="noopener noreferrer">${text}</a>`;
}

function inlineFmt(text: string): string {
  return text
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*\*(.+?)\*\*\*/g, '<strong><em>$1</em></strong>')
    .replace(/\*\*(.+?)\*\*/g, '<strong>$1</strong>')
    .replace(/\*(.+?)\*/g, '<em>$1</em>')
    .replace(/__(.+?)__/g, '<strong>$1</strong>')
    .replace(/_(.+?)_/g, '<em>$1</em>')
    .replace(/~~(.+?)~~/g, '<del>$1</del>')
    .replace(/\[([^\]]+)\]\(([^)]+)\)/g, link);
}

export function renderMarkdownBlocks(md: string): MdBlock[] {
  const blocks: MdBlock[] = [];
  const rawLines = md.split('\n');
  let i = 0;

  // Every non-blank line becomes its own annotatable block (one row per source
  // line, like a code diff) — only fenced code blocks span multiple lines,
  // since splitting mid-fence would break the syntax.
  while (i < rawLines.length) {
    const raw = rawLines[i];
    if (raw === undefined) break;
    const lineNum = i + 1;

    if (!raw.trim()) { i++; continue; }

    if (raw.trimStart().startsWith('```')) {
      const start = i;
      const lang = raw.replace(/^\s*```/, '').trim().match(/^[\w+-]*/)?.[0];
      i++;
      const codeLines: string[] = [];
      let line = rawLines[i];
      while (line !== undefined && !line.trimStart().startsWith('```')) {
        codeLines.push(esc(line));
        line = rawLines[++i];
      }
      i++;
      blocks.push({
        lineStart: start + 1,
        lineEnd: i,
        html: `<pre><code class="language-${lang || 'text'}">${codeLines.join('\n')}</code></pre>`,
      });
      continue;
    }

    const [, hashes, heading] = raw.match(/^(#{1,6})\s+(.*)/) ?? [];
    if (hashes !== undefined && heading !== undefined) {
      const level = hashes.length;
      blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: `<h${level}>${inlineFmt(esc(heading))}</h${level}>` });
      i++;
      continue;
    }

    if (/^[-*_]{3,}\s*$/.test(raw)) {
      blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: '<hr/>' });
      i++;
      continue;
    }

    if (raw.startsWith('>')) {
      const text = inlineFmt(esc(raw.replace(/^>\s?/, '')));
      blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: `<blockquote><p>${text}</p></blockquote>` });
      i++;
      continue;
    }

    const [, item] = raw.match(/^[-*+]\s(.*)/) ?? [];
    if (item !== undefined) {
      const text = inlineFmt(esc(item));
      blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: `<ul><li>${text}</li></ul>` });
      i++;
      continue;
    }

    const [, num, rest] = raw.match(/^(\d+)\.\s(.*)/) ?? [];
    if (num !== undefined && rest !== undefined) {
      const text = inlineFmt(esc(rest));
      blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: `<ol start="${num}"><li>${text}</li></ol>` });
      i++;
      continue;
    }

    blocks.push({ lineStart: lineNum, lineEnd: lineNum, html: `<p>${inlineFmt(esc(raw))}</p>` });
    i++;
  }

  return blocks;
}
