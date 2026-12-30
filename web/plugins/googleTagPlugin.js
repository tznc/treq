// @ts-check
// Replaces the preset's gtag plugin so Google Consent Mode defaults run before
// gtag('config'). Preset plugins inject head tags before site plugins, so the
// consent default cannot be placed ahead of the preset's own config call.

// EEA, UK and Switzerland: analytics cookies need consent before they are set.
const CONSENT_REGIONS = [
  'AT', 'BE', 'BG', 'HR', 'CY', 'CZ', 'DK', 'EE', 'FI', 'FR', 'DE', 'GR', 'HU', 'IE', 'IT', 'LV',
  'LT', 'LU', 'MT', 'NL', 'PL', 'PT', 'RO', 'SK', 'SI', 'ES', 'SE', 'IS', 'LI', 'NO', 'GB', 'CH',
];

const {CONSENT_STORAGE_KEY} = require('../src/lib/consent');

// GA4 counts a page only after a real interaction (pointer, key, scroll or
// touch) and 2 seconds on the page: crawlers that run JavaScript in a
// normal-looking browser either never interact or scroll on load and leave, so
// they no longer show up as direct single-page sessions.
//
// Headless and automated browsers run gtag.js like a visitor; GA4's built-in
// bot filter misses them, so they show up as direct single-page sessions.
// AI assistants fetching a page for a user (ChatGPT-User, Claude-User, ...),
// link previews, browser automation and HTTP libraries count too.
const BOT_USER_AGENT =
  /bot|crawl|spider|slurp|headless|lighthouse|pagespeed|-user\/|inspectiontool|externalhit|puppeteer|playwright|phantomjs|python|curl|wget|axios|node-fetch/i;

// Headless Chrome with a normal user agent still gives itself away: it reports
// no preferred languages, or a window with no size.
const HEADLESS_CHECK =
  '(navigator.languages && navigator.languages.length === 0) || (window.outerWidth === 0 && window.outerHeight === 0)';

const ADS_DENIED = {ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied'};

/**
 * @param {string} trackingID
 * @returns {import('@docusaurus/types').HtmlTagObject[]}
 */
function buildGoogleTagHeadTags(trackingID) {
  const regionDefault = {...ADS_DENIED, analytics_storage: 'denied', region: CONSENT_REGIONS, wait_for_update: 500};
  const globalDefault = {...ADS_DENIED, analytics_storage: 'granted'};
  return [
    {tagName: 'link', attributes: {rel: 'preconnect', href: 'https://www.google-analytics.com'}},
    {tagName: 'link', attributes: {rel: 'preconnect', href: 'https://www.googletagmanager.com'}},
    {
      tagName: 'script',
      innerHTML: `
if (navigator.webdriver || ${BOT_USER_AGENT}.test(navigator.userAgent) || ${HEADLESS_CHECK}) window['ga-disable-${trackingID}'] = true;
window.dataLayer = window.dataLayer || [];
function gtag(){dataLayer.push(arguments);}
gtag('consent', 'default', ${JSON.stringify(regionDefault)});
gtag('consent', 'default', ${JSON.stringify(globalDefault)});
try {
  var c = localStorage.getItem('${CONSENT_STORAGE_KEY}');
  if (c === 'granted' || c === 'denied') gtag('consent', 'update', {analytics_storage: c});
} catch (e) {}
gtag('js', new Date());
gtag('config', '${trackingID}', {send_page_view: false});
(function () {
  var types = ['pointerdown', 'keydown', 'scroll', 'touchstart'];
  var interacted = false;
  var dwelled = false;
  function send() {
    if (!interacted || !dwelled || window.treqEngaged) return;
    window.treqEngaged = true;
    // Not the fragment: /auth/callback/ receives the session tokens there.
    gtag('event', 'page_view', {page_location: window.location.href.split('#')[0], page_title: window.document.title});
  }
  function engage() {
    types.forEach(function (t) { window.removeEventListener(t, engage, true); });
    interacted = true;
    send();
  }
  setTimeout(function () { dwelled = true; send(); }, 2000);
  types.forEach(function (t) { window.addEventListener(t, engage, {capture: true, passive: true}); });
})();
`,
    },
    {
      tagName: 'script',
      attributes: {async: true, src: `https://www.googletagmanager.com/gtag/js?id=${trackingID}`},
    },
  ];
}

/** @param {import('@docusaurus/types').LoadContext} _context @param {{trackingID: string}} options */
function googleTagPlugin(_context, options) {
  return {
    name: 'google-tag-plugin',
    // Sends page_view on client-side navigation, once the visitor has interacted.
    getClientModules() {
      return [require.resolve('./gtagRouteModule')];
    },
    injectHtmlTags() {
      return {headTags: buildGoogleTagHeadTags(options.trackingID)};
    },
  };
}

module.exports = googleTagPlugin;
module.exports.buildGoogleTagHeadTags = buildGoogleTagHeadTags;
module.exports.CONSENT_REGIONS = CONSENT_REGIONS;
