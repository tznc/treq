import {withTrailingSlash} from './trailingSlash';

const SITE_URL = 'https://treq.dev';
const ORG = {'@type': 'Organization', name: 'Treq', url: SITE_URL};

// An answer page sits one level below its topic hub: /learn/answers/<topic>/<page>/.
const ANSWER_PAGE = /^\/learn\/answers\/[^/]+\/[^/]+\/?$/;

type DocMetadata = {
  title: string;
  description?: string | undefined;
  permalink: string;
  lastUpdatedAt?: number | null | undefined;
};

// JSON-LD for a docs, Learn or Compare page, chosen by its route.
export function buildDocSchema({title, description, permalink, lastUpdatedAt}: DocMetadata) {
  const url = withTrailingSlash(`${SITE_URL}${permalink}`);
  const dateModified = lastUpdatedAt ? {dateModified: new Date(lastUpdatedAt * 1000).toISOString()} : {};

  // Each answer page asks one question; its description is the short answer.
  if (ANSWER_PAGE.test(permalink) && description) {
    return {
      '@context': 'https://schema.org',
      '@type': 'FAQPage',
      url,
      ...dateModified,
      mainEntity: [
        {'@type': 'Question', name: title, acceptedAnswer: {'@type': 'Answer', text: description}},
      ],
    };
  }

  const base = {
    '@context': 'https://schema.org',
    ...(description ? {description} : {}),
    url,
    ...dateModified,
  };

  if (permalink.includes('/how-to/')) {
    return {'@type': 'HowTo', name: title, ...base, publisher: ORG};
  }

  if (permalink.startsWith('/learn/tutorials/')) {
    return {
      '@type': 'LearningResource',
      name: title,
      ...base,
      learningResourceType: 'Tutorial',
      educationalLevel: 'Beginner',
      provider: ORG,
    };
  }

  if (permalink.startsWith('/learn/')) {
    return {
      '@type': 'LearningResource',
      name: title,
      ...base,
      educationalLevel: 'Beginner',
      provider: ORG,
    };
  }

  return {'@type': 'TechArticle', headline: title, ...base, publisher: ORG};
}
