import {buildDocSchema} from './docSchema';

const answer = {
  title: 'Remove a Locked Git Worktree',
  description: 'Unlock it, or force removal with git worktree remove -f -f.',
  permalink: '/learn/answers/worktrees/remove-locked-worktree/',
  // Docusaurus gives the git date in milliseconds.
  lastUpdatedAt: 1764547200000,
};
const AUTHOR = {author: {'@id': 'https://treq.dev/#organization'}};

test('an answer page is a FAQPage with its title as the question and its description as the answer', () => {
  expect(buildDocSchema(answer)).toEqual({
    '@context': 'https://schema.org',
    '@type': 'FAQPage',
    url: 'https://treq.dev/learn/answers/worktrees/remove-locked-worktree/',
    dateModified: '2025-12-01T00:00:00.000Z',
    ...AUTHOR,
    mainEntity: [
      {
        '@type': 'Question',
        name: 'Remove a Locked Git Worktree',
        acceptedAnswer: {'@type': 'Answer', text: 'Unlock it, or force removal with git worktree remove -f -f.'},
      },
    ],
  });
});

test('answer hubs and answers without a description stay learning resources', () => {
  expect(buildDocSchema({...answer, permalink: '/learn/answers/worktrees/'})['@type']).toBe('LearningResource');
  expect(buildDocSchema({...answer, description: ''})['@type']).toBe('LearningResource');
});

test('docs pages stay tech articles', () => {
  expect(buildDocSchema({...answer, permalink: '/docs/concepts/workspaces/'})['@type']).toBe('TechArticle');
});

// The git dates of the page's file, and the Treq organization as author.
test('learn and compare pages carry datePublished, dateModified and the organization as author', () => {
  for (const permalink of ['/learn/git-worktrees-for-ai/', '/compare/treq-vs-orca/']) {
    expect(buildDocSchema({...answer, permalink, createdAt: 1733011200000})).toMatchObject({
      datePublished: '2024-12-01T00:00:00.000Z',
      dateModified: '2025-12-01T00:00:00.000Z',
      ...AUTHOR,
    });
  }
});

test('docs pages and pages without git dates get no author or dates', () => {
  const docs = buildDocSchema({...answer, permalink: '/docs/intro/', createdAt: 1733011200000});
  expect(docs).not.toHaveProperty('author');
  const untracked = buildDocSchema({...answer, permalink: '/compare/x/', lastUpdatedAt: null, createdAt: undefined});
  expect(untracked).not.toHaveProperty('datePublished');
  expect(untracked).not.toHaveProperty('dateModified');
});
