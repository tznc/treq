import {describe, expect, it} from '@jest/globals';
import {desktopCallbackLink, signInCallbackQuery} from './utils';

describe('desktop sign-in state', () => {
  it('carries the app state from /sign-in to the OAuth callback', () => {
    expect(signInCallbackQuery('desktop', null, 'n0nce_-AZ')).toBe('source=desktop&state=n0nce_-AZ');
    expect(signInCallbackQuery('desktop', null, null)).toBe('source=desktop');
  });

  it('hands the state back to the app unchanged', () => {
    const link = desktopCallbackLink('8c1f0c7e-1d2b-4b6e-9a51-0f6c2d1e3a4b', 'n0nce_-AZ');
    expect(link).toBe('treq://auth/callback?token=8c1f0c7e-1d2b-4b6e-9a51-0f6c2d1e3a4b&state=n0nce_-AZ');
    expect(new URL(link).searchParams.get('state')).toBe('n0nce_-AZ');
  });

  it('keeps the old link when the app sent no state', () => {
    expect(desktopCallbackLink('t1', null)).toBe('treq://auth/callback?token=t1');
  });
});
