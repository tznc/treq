// Plans on the pricing page (prds/billing-and-teams.md, "Plans"). Only list
// what the service enforces today. A feature that is gated but not open to
// everyone yet says "private alpha". Team is listed only when the `teams`
// feature flag is on; otherwise the page offers CONTACT_EMAIL instead.

export const CONTACT_EMAIL = 'support@treq.dev';

const TEAM_OFFER = {
  '@type': 'Offer',
  name: 'Team',
  price: '199',
  priceCurrency: 'USD',
  unitText: 'month',
  description:
    'Everything in Pro for 5 members, with a shared GitHub App installation. Each extra member is US$8 per month. Billed per month.',
};

export const pricingSchema = (teams: boolean) => ({
  '@context': 'https://schema.org',
  '@type': 'Product',
  name: 'Treq',
  description:
    `Open source desktop app for running coding agents in stacked workspaces. Free on your machine. ${teams ? 'Pro and Team add' : 'Pro adds'} the Treq GitHub App and Linear. Cloud workspaces are pay-as-you-go at one price per size on every provider, from US$0.20 per hour, billed by the second.`,
  url: 'https://treq.dev/pricing',
  brand: {
    '@type': 'Brand',
    name: 'Treq',
  },
  offers: [
    {
      '@type': 'Offer',
      name: 'Free',
      price: '0',
      priceCurrency: 'USD',
      description:
        'The full desktop app. GitHub through your local gh CLI, for any repository.',
    },
    {
      '@type': 'Offer',
      name: 'Pro',
      price: '15',
      priceCurrency: 'USD',
      unitText: 'user/month',
      description:
        'The Treq GitHub App and the Linear integration (OAuth or personal API key). Billed per user per month. Cloud workspaces are pay-as-you-go at one price per size on every provider, billed by the second.',
    },
    ...(teams ? [TEAM_OFFER] : []),
  ],
});

type FaqItem = {question: string; answer: string};

const ALL_FAQ_ITEMS: (FaqItem & {teamsOnly?: true})[] = [
  {
    question: 'What is free, and what do I pay for?',
    answer:
      "The desktop app is free and open source, and runs everything on your machine. GitHub works through your local gh CLI, for any repository. You pay for Pro features, some of which run on Treq's servers: the Treq GitHub App and the Linear integration. Cloud workspaces are pay-as-you-go on top of Pro, at one price per size on every provider, from US$0.20 per hour, billed by the second. If you bring your own Boat, Daytona, or E2B account, the provider bills you for the machine and Treq charges a fixed fee per size, from US$0.0085 per hour.",
  },
  {
    question: 'How is Pro billed?',
    answer:
      'Checkout asks for a card, and Stripe charges it at the start of each monthly period. If you cancel, Pro stays on until the end of the period you already paid for.',
  },
  {
    teamsOnly: true,
    question: 'How do Team seats count?',
    answer:
      'Team costs US$199 per month and includes 5 members, counting the owner. Each member beyond 5 adds US$8 per month, prorated from the day they join. Pending invites are not billed. An invite link works once and expires after 7 days. A member who leaves or is removed loses Pro at once, and their seat stops billing.',
  },
];

export function faqItems(teams: boolean): FaqItem[] {
  return [
    ...ALL_FAQ_ITEMS.filter((item) => teams || !item.teamsOnly).map(
      ({question, answer}) => ({question, answer}),
    ),
    {
      question: 'Is the desktop app still free on Pro?',
      answer: `Yes. ${teams ? 'Pro and Team are cloud subscriptions' : 'Pro is a cloud subscription'} on top of the same open source desktop app. Your local workspaces stay on your machine either way.`,
    },
    {
      question: 'How do I upgrade?',
      answer: teams
        ? 'Create an account, then start Pro from the Subscription tab of your dashboard. For Team, create an organization on the Team tab, buy Team there, and send your teammates their invite links.'
        : `Create an account, then start Pro from the Subscription tab of your dashboard. Need more? Email ${CONTACT_EMAIL}.`,
    },
  ];
}

export const faqSchema = (items: FaqItem[]) => ({
  '@context': 'https://schema.org',
  '@type': 'FAQPage',
  mainEntity: items.map((item) => ({
    '@type': 'Question',
    name: item.question,
    acceptedAnswer: {'@type': 'Answer', text: item.answer},
  })),
});
