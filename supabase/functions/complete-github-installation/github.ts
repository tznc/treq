// The GitHub side of completing an installation: the REST implementation of
// GitHubInstallationAccess (lib.ts). index.ts passes it the App's OAuth
// client credentials; tests pass a fake fetch, and service-qa replaces the
// whole adapter with a stub.
//
// With "Request user authorization (OAuth) during installation" on, GitHub
// redirects to the App's callback URL with a `code`. POST
// /login/oauth/access_token turns it into a user access token, and
// GET /user/installations lists the installations of this App that the user
// can access. Taking over another user's link also needs GET /user (a User
// account) or GET /user/memberships/orgs/{org} (an Organization, which needs
// the App's "Members: read" organization permission; without it relinking
// fails closed). The grant (access and refresh token) is then kept in Vault
// (github_user_tokens) so treq can call GitHub as the user later.

import { getInstallation } from "../_shared/github/app.ts";
import { parseUserGrant } from "../_shared/github/user-token.ts";
import type { GitHubInstallationAccess } from "./lib.ts";

export type GitHubAppOAuthCredentials = {
  /** GITHUB_APP_CLIENT_ID: the Client ID on the App's settings page. */
  clientId: string;
  /** GITHUB_APP_CLIENT_SECRET: one of the App's client secrets. */
  clientSecret: string;
};

/** Pages of 100 read from /user/installations before answering false. */
export const MAX_INSTALLATION_PAGES = 10;

const PER_PAGE = 100;
const USER_AGENT = "treq-github-app/1.0";

export function githubInstallationAccess(
  credentials: GitHubAppOAuthCredentials,
  fetchImpl: typeof fetch = fetch,
  now: () => number = Date.now,
): GitHubInstallationAccess {
  return {
    async exchangeCode(code) {
      if (!credentials.clientId || !credentials.clientSecret) {
        throw new Error(
          "GITHUB_APP_CLIENT_ID and GITHUB_APP_CLIENT_SECRET must be configured",
        );
      }
      const res = await fetchImpl(
        "https://github.com/login/oauth/access_token",
        {
          method: "POST",
          headers: {
            Accept: "application/json",
            "Content-Type": "application/x-www-form-urlencoded",
            "User-Agent": USER_AGENT,
          },
          body: new URLSearchParams({
            client_id: credentials.clientId,
            client_secret: credentials.clientSecret,
            code,
          }).toString(),
        },
      );
      if (!res.ok) {
        await res.body?.cancel();
        throw new Error(`GitHub token exchange → ${res.status}`);
      }
      return parseUserGrant(await res.json(), now());
    },

    async userCanAccessInstallation(userToken, installationId) {
      for (let page = 1; page <= MAX_INSTALLATION_PAGES; page++) {
        const res = await fetchImpl(
          `https://api.github.com/user/installations?per_page=${PER_PAGE}&page=${page}`,
          {
            headers: {
              Authorization: `Bearer ${userToken}`,
              Accept: "application/vnd.github+json",
              "X-GitHub-Api-Version": "2022-11-28",
              "User-Agent": USER_AGENT,
            },
          },
        );
        if (!res.ok) {
          await res.body?.cancel();
          throw new Error(`GitHub GET /user/installations → ${res.status}`);
        }
        const { installations = [], total_count: total = 0 } =
          (await res.json()) as {
            installations?: { id: number }[];
            total_count?: number;
          };
        if (installations.some((i) => i.id === installationId)) return true;
        if (installations.length < PER_PAGE || page * PER_PAGE >= total)
          return false;
      }
      return false;
    },

    getInstallation,

    async userAdministersAccount(userToken, account) {
      const url =
        account.type === "Organization"
          ? `https://api.github.com/user/memberships/orgs/${encodeURIComponent(account.login)}`
          : "https://api.github.com/user";
      const res = await fetchImpl(url, {
        headers: {
          Authorization: `Bearer ${userToken}`,
          Accept: "application/vnd.github+json",
          "X-GitHub-Api-Version": "2022-11-28",
          "User-Agent": USER_AGENT,
        },
      });
      // 404: not a member; 403: the App cannot read memberships.
      if (res.status === 403 || res.status === 404) {
        await res.body?.cancel();
        return false;
      }
      if (!res.ok) {
        await res.body?.cancel();
        throw new Error(`GitHub GET ${new URL(url).pathname} → ${res.status}`);
      }
      const data = (await res.json()) as {
        id?: number;
        state?: string;
        role?: string;
      };
      return account.type === "Organization"
        ? data.state === "active" && data.role === "admin"
        : data.id === account.id;
    },
  };
}
