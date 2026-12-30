// @ts-check
const vm = require('vm');
const {buildGoogleTagHeadTags, CONSENT_REGIONS} = require('./googleTagPlugin');

/**
 * Runs the inline head script the way a browser would and returns its window.
 * @param {{userAgent: string, webdriver: boolean, languages?: string[]}} [navigator]
 * @param {{outerWidth: number, outerHeight: number}} [screen]
 * @returns {any}
 */
function runHeadScript(
  navigator = {userAgent: 'Mozilla/5.0 Chrome/131.0', webdriver: false, languages: ['en-US']},
  screen = {outerWidth: 1440, outerHeight: 900},
) {
  const script = buildGoogleTagHeadTags('G-TEST').find((t) => t.innerHTML)?.innerHTML ?? '';
  /** @type {Record<string, Function[]>} */
  const listeners = {};
  /** @type {{fn: Function, ms: number}[]} */
  const timers = [];
  /** @type {any} */
  const page = {
    localStorage: {getItem: () => null},
    navigator,
    ...screen,
    location: {href: 'https://treq.dev/learn/'},
    document: {title: 'Learn | Treq'},
    listeners,
    timers,
    setTimeout: (/** @type {Function} */ fn, /** @type {number} */ ms) => timers.push({fn, ms}),
    addEventListener: (/** @type {string} */ type, /** @type {Function} */ fn) => {
      listeners[type] = [...(listeners[type] || []), fn];
    },
    removeEventListener: (/** @type {string} */ type, /** @type {Function} */ fn) => {
      listeners[type] = (listeners[type] || []).filter((f) => f !== fn);
    },
  };
  page.window = page;
  vm.runInNewContext(script, page);
  return page;
}

/**
 * Every gtag() call the head script queued, e.g. ['consent', 'default', {...}].
 * @returns {any[][]}
 */
function gtagCalls() {
  return runHeadScript().dataLayer.map((/** @type {IArguments} */ args) => Array.from(args));
}

const consentDefaults = () =>
  gtagCalls()
    .filter(([command, action]) => command === 'consent' && action === 'default')
    .map(([, , settings]) => settings);

test('consent defaults are set before gtag config', () => {
  const commands = gtagCalls().map(([command, action]) => `${command} ${action}`);
  expect(commands.indexOf('consent default')).toBeLessThan(commands.indexOf('config G-TEST'));
});

test('analytics is denied by default in consent regions and granted elsewhere', () => {
  const [regional, everywhere] = consentDefaults();
  expect(regional).toMatchObject({region: CONSENT_REGIONS, analytics_storage: 'denied', ad_storage: 'denied'});
  expect(everywhere).toMatchObject({analytics_storage: 'granted', ad_storage: 'denied'});
  expect(everywhere.region).toBeUndefined();
});

test('covers EEA, UK and Switzerland', () => {
  expect(CONSENT_REGIONS).toEqual(expect.arrayContaining(['DE', 'FR', 'IE', 'NO', 'IS', 'LI', 'GB', 'CH']));
  expect(CONSENT_REGIONS).toHaveLength(32);
});

test('loads gtag.js for the tracking id', () => {
  const src = buildGoogleTagHeadTags('G-TEST').find((t) => t.attributes?.src)?.attributes?.src;
  expect(src).toBe('https://www.googletagmanager.com/gtag/js?id=G-TEST');
});

test('keeps analytics on for real browsers', () => {
  expect(runHeadScript()['ga-disable-G-TEST']).toBeUndefined();
});

test.each([
  ['automated browsers', {userAgent: 'Mozilla/5.0 Chrome/131.0', webdriver: true}],
  ['headless Chrome', {userAgent: 'Mozilla/5.0 HeadlessChrome/131.0', webdriver: false}],
  ['crawlers', {userAgent: 'Mozilla/5.0 (compatible; AhrefsBot/7.0)', webdriver: false}],
  ['Lighthouse', {userAgent: 'Mozilla/5.0 Chrome-Lighthouse', webdriver: false}],
  ['ChatGPT fetches', {userAgent: 'Mozilla/5.0 (compatible; ChatGPT-User/1.0)', webdriver: false}],
  ['Claude fetches', {userAgent: 'Mozilla/5.0 (compatible; Claude-User/1.0)', webdriver: false}],
  ['Perplexity fetches', {userAgent: 'Mozilla/5.0 (compatible; Perplexity-User/1.0)', webdriver: false}],
  ['Google inspection', {userAgent: 'Mozilla/5.0 (compatible; Google-InspectionTool/1.0)', webdriver: false}],
  ['link previews', {userAgent: 'facebookexternalhit/1.1', webdriver: false}],
  ['Puppeteer', {userAgent: 'Mozilla/5.0 Puppeteer', webdriver: false}],
  ['Playwright', {userAgent: 'Mozilla/5.0 Playwright/1.50', webdriver: false}],
  ['PhantomJS', {userAgent: 'Mozilla/5.0 PhantomJS/2.1', webdriver: false}],
  ['scripts', {userAgent: 'python-requests/2.32', webdriver: false}],
  ['curl', {userAgent: 'curl/8.5.0', webdriver: false}],
  ['browsers with no languages', {userAgent: 'Mozilla/5.0 Chrome/131.0', webdriver: false, languages: []}],
])('disables analytics for %s', (_name, navigator) => {
  expect(runHeadScript(navigator)['ga-disable-G-TEST']).toBe(true);
});

test('disables analytics for windows with no size, as headless browsers report', () => {
  const navigator = {userAgent: 'Mozilla/5.0 Chrome/131.0', webdriver: false, languages: ['en-US']};
  expect(runHeadScript(navigator, {outerWidth: 0, outerHeight: 0})['ga-disable-G-TEST']).toBe(true);
});

/** @param {any} page */
const pageViews = (page) =>
  page.dataLayer.map((/** @type {IArguments} */ a) => Array.from(a))
    .filter((/** @type {any[]} */ [c, e]) => c === 'event' && e === 'page_view');

test('config does not send a page_view on load', () => {
  const config = gtagCalls().find(([command]) => command === 'config');
  expect(config?.[2]).toMatchObject({send_page_view: false});
});

test('sends no page_view until the visitor interacts', () => {
  expect(pageViews(runHeadScript())).toHaveLength(0);
});

/** @param {any} page @param {string} type */
const interact = (page, type = 'scroll') => {
  for (const fn of page.listeners[type] ?? []) fn();
};
/** @param {any} page */
const wait2s = (page) => {
  for (const {fn, ms} of page.timers.splice(0)) if (ms <= 2000) fn();
};

test('sends no page_view after 2 seconds without interaction', () => {
  const page = runHeadScript();
  wait2s(page);
  expect(pageViews(page)).toHaveLength(0);
});

test('sends no page_view for an interaction in the first 2 seconds until 2 seconds pass', () => {
  const page = runHeadScript();
  interact(page);
  expect(pageViews(page)).toHaveLength(0);
  expect(page.treqEngaged).toBeUndefined();
  wait2s(page);
  expect(pageViews(page)).toHaveLength(1);
});

test.each(['pointerdown', 'keydown', 'scroll', 'touchstart'])('sends one page_view on the first %s after 2 seconds', (type) => {
  const page = runHeadScript();
  wait2s(page);
  for (const fn of page.listeners[type]) fn();
  for (const fn of page.listeners.scroll ?? []) fn();
  expect(pageViews(page)).toEqual([
    ['event', 'page_view', {page_location: 'https://treq.dev/learn/', page_title: 'Learn | Treq'}],
  ]);
  expect(page.treqEngaged).toBe(true);
});

test('the page_view leaves out the URL fragment, where auth tokens arrive', () => {
  const page = runHeadScript();
  page.location.href = 'https://treq.dev/auth/callback/?next=x#access_token=secret&refresh_token=secret';
  for (const fn of page.listeners.pointerdown) fn();
  expect(pageViews(page)).toEqual([
    ['event', 'page_view', {page_location: 'https://treq.dev/auth/callback/?next=x', page_title: 'Learn | Treq'}],
  ]);
});
