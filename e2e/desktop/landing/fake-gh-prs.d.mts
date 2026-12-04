/** The fixture pull requests `fake-gh.mjs` answers with. */
export const prs: ReadonlyArray<{ number: number; title: string; headRefName: string; url: string }>;
export const REPO: string;
export function author(login: string): { login: string; avatarUrl: null };
