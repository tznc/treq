import { expect, test, type Page } from '@playwright/test';
import { pricingSchema } from '../src/lib/pricing';

// The pricing page, reached from the home page through the navbar.
async function openPricing(page: Page) {
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Pricing' }).click();
  await expect(page.getByRole('heading', { name: 'Pricing', level: 1 })).toBeVisible();
  return page.getByRole('region', { name: 'Plans' });
}

// The shipped build has the `teams` feature flag off: Team is hidden and a
// contact card takes its place.
test('lists Free and Pro with their prices, and a contact card', async ({ page }) => {
  const plans = await openPricing(page);

  const free = plans.getByRole('article', { name: 'Free' });
  await expect(free).toContainText('$0');
  await expect(free).toContainText('gh');
  await expect(free).not.toContainText('Linear');

  const pro = plans.getByRole('article', { name: 'Pro' });
  await expect(pro).toContainText('$15');
  await expect(pro).toContainText('/user/month');
  await expect(pro).not.toContainText(/trial/i);
  await expect(pro).toContainText('Cloud workspaces, pay-as-you-go from US$0.20 per hour');
  await expect(pro).toContainText('Linear integration');
  await expect(pro).not.toContainText(/mobile/i);

  await expect(plans.getByRole('article', { name: 'Team' })).toHaveCount(0);
  const contact = plans.getByRole('article', { name: 'Need more?' });
  await expect(contact.getByRole('link', { name: 'Contact us' })).toHaveAttribute(
    'href',
    'mailto:support@treq.dev',
  );
});

test('points each plan at the right next step', async ({ page }) => {
  const plans = await openPricing(page);
  await expect(plans.getByRole('link', { name: 'Download Treq' })).toHaveAttribute(
    'href',
    '/download/',
  );
  await expect(plans.getByRole('link', { name: 'Get Pro' })).toHaveAttribute(
    'href',
    '/dashboard/?tab=account',
  );
  await expect(plans.getByRole('link', { name: 'Set up Team' })).toHaveCount(0);
});

test('compares Free and Pro', async ({ page }) => {
  await openPricing(page);
  const table = page.getByRole('region', { name: 'Feature comparison' }).getByRole('table');
  await expect(table.getByRole('columnheader')).toHaveText(['Feature', 'Free', 'Pro']);
  await expect(table).not.toContainText(/trial/i);
});

test('answers what is paid, and never mentions Team', async ({ page }) => {
  await openPricing(page);
  const faq = page.getByRole('region', { name: 'Frequently asked questions' });

  await faq.getByText('What is free, and what do I pay for?').click();
  await expect(faq).toContainText('servers');

  await expect(faq).not.toContainText(/trial/i);

  await expect(faq.getByText('How do Team seats count?')).toHaveCount(0);
});

test('describes the plans in the Product JSON-LD', () => {
  const schema = pricingSchema(false);
  expect(schema['@type']).toBe('Product');
  expect(
    schema.offers.map((offer) => [offer.name, offer.price, offer.priceCurrency]),
  ).toEqual([
    ['Free', '0', 'USD'],
    ['Pro', '15', 'USD'],
  ]);
  expect(JSON.stringify(schema)).not.toMatch(/mobile/i);
});
