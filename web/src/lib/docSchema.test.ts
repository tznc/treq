import {buildDocSchema} from './docSchema';

const answer = {
  title: 'Remove a Locked Git Worktree',
  description: 'Unlock it, or force removal with git worktree remove -f -f.',
  permalink: '/learn/answers/worktrees/remove-locked-worktree/',
  lastUpdatedAt: 1764547200,
};

test('an answer page is a FAQPage with its title as the question and its description as the answer', () => {
  expect(buildDocSchema(answer)).toEqual({
    '@context': 'https://schema.org',
    '@type': 'FAQPage',
    url: 'https://treq.dev/learn/answers/worktrees/remove-locked-worktree/',
    dateModified: '2025-12-01T00:00:00.000Z',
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
