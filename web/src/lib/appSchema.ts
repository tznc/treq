import {DOWNLOAD_HREF} from './downloads';

// The homepage's SoftwareApplication node. publisher points at the
// Organization node that plugins/jsonLdPlugin.js adds to every page.
export const SOFTWARE_APP_SCHEMA = {
  '@context': 'https://schema.org',
  '@type': 'SoftwareApplication',
  name: 'Treq',
  description:
    'Stacking Agent Development Environment that isolates each agent and rebases stacked PRs when the base moves.',
  url: 'https://treq.dev',
  applicationCategory: 'DeveloperApplication',
  operatingSystem: ['macOS', 'Windows', 'Linux'],
  offers: {
    '@type': 'Offer',
    price: '0',
    priceCurrency: 'USD',
  },
  downloadUrl: DOWNLOAD_HREF,
  codeRepository: 'https://github.com/tznc/treq',
  license: 'https://www.apache.org/licenses/LICENSE-2.0',
  publisher: {'@id': 'https://treq.dev/#organization'},
};
