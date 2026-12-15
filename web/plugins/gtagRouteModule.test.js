// @ts-check
const {sendRoutePageView} = require('./gtagRouteModule');

const location = (/** @type {string} */ pathname) => ({pathname, search: '', hash: ''});

/** @param {boolean} engaged */
function fakeWindow(engaged) {
  /** @type {any[][]} */
  const calls = [];
  return {calls, win: {treqEngaged: engaged, location: {origin: 'https://treq.dev'}, gtag: (/** @type {any[]} */ ...a) => calls.push(a)}};
}

test('sends a page_view on navigation once the visitor has interacted', () => {
  const {calls, win} = fakeWindow(true);
  sendRoutePageView(win, location('/compare/'), location('/learn/'), 'Compare | Treq');
  expect(calls).toEqual([['event', 'page_view', {page_location: 'https://treq.dev/compare/', page_title: 'Compare | Treq'}]]);
});

test('sends nothing before the visitor interacts', () => {
  const {calls, win} = fakeWindow(false);
  sendRoutePageView(win, location('/compare/'), location('/learn/'), 'Compare | Treq');
  expect(calls).toEqual([]);
});

test('sends nothing on the first render or when the URL did not change', () => {
  const {calls, win} = fakeWindow(true);
  sendRoutePageView(win, location('/learn/'), null, 'Learn | Treq');
  sendRoutePageView(win, location('/learn/'), location('/learn/'), 'Learn | Treq');
  expect(calls).toEqual([]);
});

test('leaves out the URL fragment and sends nothing when only the fragment changed', () => {
  const {calls, win} = fakeWindow(true);
  const callback = {pathname: '/auth/callback/', search: '?next=x', hash: '#access_token=secret'};
  sendRoutePageView(win, callback, location('/login/'), 'Signing in | Treq');
  sendRoutePageView(win, {...callback, hash: '#other'}, callback, 'Signing in | Treq');
  expect(calls).toEqual([['event', 'page_view', {page_location: 'https://treq.dev/auth/callback/?next=x', page_title: 'Signing in | Treq'}]]);
});
