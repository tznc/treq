import {CONTACT_EMAIL, faqItems, faqSchema, pricingSchema} from './pricing';

describe.each([true, false])('with teams=%s', (teams) => {
  test('faqSchema mirrors every visible pricing FAQ as a FAQPage', () => {
    const items = faqItems(teams);
    const schema = faqSchema(items);
    expect(schema['@type']).toBe('FAQPage');
    expect(schema.mainEntity.map((q) => [q.name, q.acceptedAnswer.text])).toEqual(
      items.map((item) => [item.question, item.answer]),
    );
  });
});

test('teams on lists the Team offer and its FAQ', () => {
  expect(pricingSchema(true).offers.map((o) => o.name)).toEqual(['Free', 'Pro', 'Team']);
  expect(JSON.stringify(faqItems(true))).toMatch(/Team/);
});

test('teams off mentions Team nowhere in the schema or FAQ', () => {
  expect(pricingSchema(false).offers.map((o) => o.name)).toEqual(['Free', 'Pro']);
  expect(JSON.stringify(pricingSchema(false))).not.toMatch(/Team/);
  expect(JSON.stringify(faqItems(false))).not.toMatch(/Team|invite/i);
});

test('contact email is support', () => {
  expect(CONTACT_EMAIL).toBe('support@treq.dev');
});
