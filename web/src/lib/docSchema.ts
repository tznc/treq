import {withTrailingSlash} from './trailingSlash';

const SITE_URL = 'https://treq.dev';
const ORG = {'@type': 'Organization', name: 'Treq', url: SITE_URL};

// An answer page sits one level below its topic hub: /learn/answers/<topic>/<page>/.
const ANSWER_PAGE = /^\/learn\/answers\/[^/]+\/[^/]+\/?$/;

type DocMetadata = {
  title: string;
  description?: string | undefined;
  permalink: string;
  // Git dates of the page's file, in milliseconds.
  lastUpdatedAt?: number | null | undefined;
  createdAt?: number | null | undefined;
};

// Learn and Compare pages credit the Organization in jsonLdPlugin, never a person.
const AUTHORED_PAGE = /^\/(learn|compare)\//;
const ORG_REF = {'@id': `${SITE_URL}/#organization`};

// JSON-LD for a docs, Learn or Compare page, chosen by its route.
export function buildDocSchema({title, description, permalink, lastUpdatedAt, createdAt}: DocMetadata) {
  const url = withTrailingSlash(`${SITE_URL}${permalink}`);
  const authored = AUTHORED_PAGE.test(permalink);
  const datesAndAuthor = {
    ...(authored && createdAt ? {datePublished: new Date(createdAt).toISOString()} : {}),
    ...(lastUpdatedAt ? {dateModified: new Date(lastUpdatedAt).toISOString()} : {}),
    ...(authored ? {author: ORG_REF} : {}),
  };

  // Each answer page asks one question; its description is the short answer.
  if (ANSWER_PAGE.test(permalink) && description) {
    return {
      '@context': 'https://schema.org',
      '@type': 'FAQPage',
      url,
      ...datesAndAuthor,
      mainEntity: [
        {'@type': 'Question', name: title, acceptedAnswer: {'@type': 'Answer', text: description}},
      ],
    };
  }

  const base = {
    '@context': 'https://schema.org',
    ...(description ? {description} : {}),
    url,
    ...datesAndAuthor,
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
