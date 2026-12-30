// @ts-check
// Replaces Docusaurus's gtag client module. GA4 gets a page_view on
// client-side navigation only after the visitor has interacted with the site
// and stayed 2 seconds (window.treqEngaged, set by googleTagPlugin's head
// script). Crawlers that run JavaScript but never scroll, click or type send
// nothing.

/**
 * @typedef {{pathname: string, search: string, hash: string}} RouteLocation
 * @param {any} win
 * @param {RouteLocation} location
 * @param {RouteLocation | null | undefined} previousLocation
 * @param {string} title
 */
function sendRoutePageView(win, location, previousLocation, title) {
  if (!win.treqEngaged || !previousLocation || typeof win.gtag !== 'function') return;
  // Not the fragment: /auth/callback/ receives the session tokens there.
  const url = location.pathname + location.search;
  if (url === previousLocation.pathname + previousLocation.search) return;
  win.gtag('event', 'page_view', {page_location: win.location.origin + url, page_title: title});
}

module.exports = {
  sendRoutePageView,
  /** @param {{location: RouteLocation, previousLocation?: RouteLocation | null}} route */
  onRouteDidUpdate({location, previousLocation}) {
    // react-helmet-async updates the title on the next tick.
    setTimeout(() => sendRoutePageView(window, location, previousLocation, document.title));
  },
};
