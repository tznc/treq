import { describe, expect, it, vi } from "vitest";
import {
  githubInstallationAccess,
  MAX_INSTALLATION_PAGES,
} from "../../supabase/functions/complete-github-installation/github.ts";
import {
  completeInstallation,
  type CompleteInstallationDeps,
  type GitHubInstallation,
  type GitHubInstallationAccess,
  type InstallationLinkStore,
} from "../../supabase/functions/complete-github-installation/lib.ts";

const USER_ID = "6f1c1f4e-6a8f-4a39-9d55-2b1f0b3f9a10";
const INSTALLATION_ID = 4242;
const STATE = "f".repeat(64);
const CODE = "0123456789abcdef0123";
const USER_TOKEN = "ghu_user_token";
const GRANT = {
  accessToken: USER_TOKEN,
  refreshToken: "ghr_refresh",
  expiresAt: "2026-11-08T08:00:00.000Z",
  refreshExpiresAt: "2027-05-08T00:00:00.000Z",
};

const installation: GitHubInstallation = {
  id: INSTALLATION_ID,
  account: { id: 99, login: "acme", type: "Organization", avatar_url: null },
  app_id: 1,
};
const OTHER_USER_ID = "0b0e7c55-21c4-4c1e-8d38-5a0f3f5c2b11";

function fakeDeps(
  github: Partial<GitHubInstallationAccess> = {},
): CompleteInstallationDeps & {
  store: InstallationLinkStore & {
    consumeIntent: ReturnType<typeof vi.fn>;
    currentLink: ReturnType<typeof vi.fn>;
    linkInstallation: ReturnType<typeof vi.fn>;
    saveUserToken: ReturnType<typeof vi.fn>;
  };
  github: { [K in keyof GitHubInstallationAccess]: ReturnType<typeof vi.fn> };
} {
  return {
    userId: USER_ID,
    hasPro: vi.fn(async () => true),
    store: {
      consumeIntent: vi.fn(async () => ({ id: "intent-1" })),
      currentLink: vi.fn(async () => null),
      linkInstallation: vi.fn(async () => ({
        result: "linked" as const,
        organization_id: null,
      })),
      saveUserToken: vi.fn(async () => {}),
    },
    github: {
      exchangeCode: vi.fn(github.exchangeCode ?? (async () => GRANT)),
      userCanAccessInstallation: vi.fn(
        github.userCanAccessInstallation ?? (async () => true),
      ),
      getInstallation: vi.fn(
        github.getInstallation ?? (async () => installation),
      ),
      userAdministersAccount: vi.fn(
        github.userAdministersAccount ?? (async () => false),
      ),
    },
  };
}

const body = { installation_id: INSTALLATION_ID, state: STATE, code: CODE };

describe("completeInstallation verifies the installer on GitHub", () => {
  it("links an installation the GitHub user can access", async () => {
    const deps = fakeDeps();
    const result = await completeInstallation(body, deps);

    expect(result).toEqual({
      status: 200,
      body: {
        ok: true,
        account_login: "acme",
        account_type: "Organization",
        organization_id: null,
      },
    });
    expect(deps.github.exchangeCode).toHaveBeenCalledWith(CODE);
    expect(deps.github.userCanAccessInstallation).toHaveBeenCalledWith(
      USER_TOKEN,
      INSTALLATION_ID,
    );
    expect(deps.store.linkInstallation).toHaveBeenCalledWith(
      installation,
      USER_ID,
    );
    expect(deps.store.saveUserToken).toHaveBeenCalledWith(USER_ID, GRANT);
  });

  it("still links when the user token cannot be saved", async () => {
    const deps = fakeDeps();
    deps.store.saveUserToken.mockRejectedValueOnce(new Error("vault down"));
    const result = await completeInstallation(body, deps);
    expect(result.status).toBe(200);
  });

  it("keeps no user token for a refused installation", async () => {
    const deps = fakeDeps({ userCanAccessInstallation: async () => false });
    await completeInstallation(body, deps);
    expect(deps.store.saveUserToken).not.toHaveBeenCalled();
  });

  it("refuses an installation the GitHub user cannot access", async () => {
    const deps = fakeDeps({ userCanAccessInstallation: async () => false });
    const result = await completeInstallation(body, deps);

    expect(result).toEqual({
      status: 403,
      body: {
        error: expect.stringContaining(
          "cannot access this GitHub App installation",
        ),
        code: "installation_not_accessible",
      },
    });
    expect(deps.store.linkInstallation).not.toHaveBeenCalled();
    // The intent is spent, so a forged callback cannot be retried with it.
    expect(deps.store.consumeIntent).toHaveBeenCalledOnce();
  });

  it.each([
    [{}],
    [{ code: "" }],
    [{ code: null }],
    [{ code: 42 }],
  ])("answers 400 github_authorization_required without a code: %j", async (extra) => {
    const deps = fakeDeps();
    const { code: _omitted, ...withoutCode } = body;
    const result = await completeInstallation(
      { ...withoutCode, ...extra },
      deps,
    );

    expect(result).toEqual({
      status: 400,
      body: {
        error: expect.stringContaining("authorization"),
        code: "github_authorization_required",
      },
    });
    expect(deps.hasPro).not.toHaveBeenCalled();
    expect(deps.store.consumeIntent).not.toHaveBeenCalled();
    expect(deps.github.exchangeCode).not.toHaveBeenCalled();
  });

  it("answers 502 when GitHub does not exchange the code", async () => {
    const deps = fakeDeps({
      exchangeCode: async () => {
        throw new Error("GitHub token exchange refused: bad_verification_code");
      },
    });
    const result = await completeInstallation(body, deps);

    expect(result).toEqual({
      status: 502,
      body: {
        error: expect.stringContaining("GitHub"),
        code: "github_verification_failed",
      },
    });
    expect(deps.github.userCanAccessInstallation).not.toHaveBeenCalled();
    expect(deps.store.linkInstallation).not.toHaveBeenCalled();
  });

  it("answers 502 when GitHub cannot list the user's installations", async () => {
    const deps = fakeDeps({
      userCanAccessInstallation: async () => {
        throw new Error("GitHub GET /user/installations → 500");
      },
    });
    const result = await completeInstallation(body, deps);

    expect(result.status).toBe(502);
    expect(result.body.code).toBe("github_verification_failed");
    expect(deps.store.linkInstallation).not.toHaveBeenCalled();
  });

  it("refuses to take over an installation another user linked unless the GitHub user administers its account", async () => {
    const deps = fakeDeps();
    deps.store.currentLink.mockResolvedValue({
      linked_user_id: OTHER_USER_ID,
      organization_id: null,
    });
    const result = await completeInstallation(body, deps);

    expect(result).toEqual({
      status: 403,
      body: {
        error: expect.stringContaining("admin"),
        code: "installation_admin_required",
      },
    });
    expect(deps.github.userAdministersAccount).toHaveBeenCalledWith(
      USER_TOKEN,
      installation.account,
    );
    expect(deps.store.linkInstallation).not.toHaveBeenCalled();
    expect(deps.store.saveUserToken).not.toHaveBeenCalled();
  });

  it("lets an admin of the installation's GitHub account relink it", async () => {
    const deps = fakeDeps({ userAdministersAccount: async () => true });
    deps.store.currentLink.mockResolvedValue({
      linked_user_id: OTHER_USER_ID,
      organization_id: null,
    });
    const result = await completeInstallation(body, deps);

    expect(result.status).toBe(200);
    expect(deps.store.linkInstallation).toHaveBeenCalledWith(
      installation,
      USER_ID,
    );
  });

  it.each([
    ["nobody linked it yet", null],
    [
      "the caller linked it",
      { linked_user_id: USER_ID, organization_id: null },
    ],
    ["its linker was deleted", { linked_user_id: null, organization_id: null }],
    [
      "a Treq organization owns it (the link function checks ownership)",
      { linked_user_id: OTHER_USER_ID, organization_id: "org-1" },
    ],
  ])("does not ask GitHub for admin rights when %s", async (_case, link) => {
    const deps = fakeDeps();
    deps.store.currentLink.mockResolvedValue(link);
    const result = await completeInstallation(body, deps);

    expect(result.status).toBe(200);
    expect(deps.github.userAdministersAccount).not.toHaveBeenCalled();
  });

  it("answers 502 when GitHub cannot confirm admin rights", async () => {
    const deps = fakeDeps({
      userAdministersAccount: async () => {
        throw new Error("GitHub GET /user → 500");
      },
    });
    deps.store.currentLink.mockResolvedValue({
      linked_user_id: OTHER_USER_ID,
      organization_id: null,
    });
    const result = await completeInstallation(body, deps);

    expect(result.status).toBe(502);
    expect(result.body.code).toBe("github_verification_failed");
    expect(deps.store.linkInstallation).not.toHaveBeenCalled();
  });

  it("keeps the intent check: a bad state is refused before GitHub is asked", async () => {
    const deps = fakeDeps();
    deps.store.consumeIntent.mockResolvedValueOnce(null);
    const result = await completeInstallation(body, deps);

    expect(result.status).toBe(403);
    expect(deps.github.exchangeCode).not.toHaveBeenCalled();
  });
});

type FetchCall = { url: string; init: RequestInit };

function fakeFetch(responses: Array<() => Response>) {
  const calls: FetchCall[] = [];
  const impl = vi.fn<typeof fetch>(async (input, init) => {
    calls.push({ url: String(input), init: init ?? {} });
    const next = responses.shift();
    if (!next) throw new Error(`unexpected fetch ${String(input)}`);
    return next();
  });
  return { calls, impl };
}

const jsonResponse =
  (value: unknown, status = 200) =>
  () =>
    new Response(JSON.stringify(value), {
      status,
      headers: { "Content-Type": "application/json" },
    });

const credentials = { clientId: "Iv1.client", clientSecret: "secret-value" };

function installationsPage(ids: number[], totalCount: number) {
  return jsonResponse({
    total_count: totalCount,
    installations: ids.map((id) => ({ id })),
  });
}

describe("githubInstallationAccess", () => {
  it("exchanges the code with the App's client credentials", async () => {
    const { calls, impl } = fakeFetch([
      jsonResponse({
        access_token: USER_TOKEN,
        token_type: "bearer",
        expires_in: 28800,
        refresh_token: "ghr_refresh",
        refresh_token_expires_in: 15638400,
      }),
    ]);
    const now = () => Date.parse("2026-11-08T00:00:00.000Z");
    const access = githubInstallationAccess(credentials, impl, now);

    await expect(access.exchangeCode(CODE)).resolves.toEqual(GRANT);
    expect(calls).toHaveLength(1);
    expect(calls[0]?.url).toBe("https://github.com/login/oauth/access_token");
    expect(calls[0]?.init.method).toBe("POST");
    expect(new Headers(calls[0]?.init.headers).get("accept")).toBe(
      "application/json",
    );
    expect(
      Object.fromEntries(new URLSearchParams(String(calls[0]?.init.body))),
    ).toEqual({
      client_id: "Iv1.client",
      client_secret: "secret-value",
      code: CODE,
    });
  });

  it("reads a grant without expiry as a token that does not expire", async () => {
    const { impl } = fakeFetch([jsonResponse({ access_token: USER_TOKEN })]);
    await expect(
      githubInstallationAccess(credentials, impl).exchangeCode(CODE),
    ).resolves.toEqual({
      accessToken: USER_TOKEN,
      refreshToken: null,
      expiresAt: null,
      refreshExpiresAt: null,
    });
  });

  it("throws when GitHub refuses the code, answers an error, or credentials are missing", async () => {
    const refused = fakeFetch([
      jsonResponse({
        error: "bad_verification_code",
        error_description: "expired",
      }),
    ]);
    await expect(
      githubInstallationAccess(credentials, refused.impl).exchangeCode(CODE),
    ).rejects.toThrow(/bad_verification_code/);

    const failing = fakeFetch([jsonResponse({ message: "boom" }, 503)]);
    await expect(
      githubInstallationAccess(credentials, failing.impl).exchangeCode(CODE),
    ).rejects.toThrow(/503/);

    const unused = fakeFetch([]);
    await expect(
      githubInstallationAccess(
        { clientId: "", clientSecret: "" },
        unused.impl,
      ).exchangeCode(CODE),
    ).rejects.toThrow(/GITHUB_APP_CLIENT_ID/);
    expect(unused.calls).toEqual([]);
  });

  it("pages through /user/installations with the user's token until it finds the id", async () => {
    const firstPage = Array.from({ length: 100 }, (_, i) => i + 1);
    const { calls, impl } = fakeFetch([
      installationsPage(firstPage, 150),
      installationsPage([INSTALLATION_ID, 7], 150),
    ]);
    const access = githubInstallationAccess(credentials, impl);

    await expect(
      access.userCanAccessInstallation(USER_TOKEN, INSTALLATION_ID),
    ).resolves.toBe(true);
    expect(calls.map((c) => c.url)).toEqual([
      "https://api.github.com/user/installations?per_page=100&page=1",
      "https://api.github.com/user/installations?per_page=100&page=2",
    ]);
    expect(new Headers(calls[0]?.init.headers).get("authorization")).toBe(
      `Bearer ${USER_TOKEN}`,
    );
  });

  it("answers false after the last page without the id", async () => {
    const { calls, impl } = fakeFetch([installationsPage([1, 2, 3], 3)]);
    await expect(
      githubInstallationAccess(credentials, impl).userCanAccessInstallation(
        USER_TOKEN,
        INSTALLATION_ID,
      ),
    ).resolves.toBe(false);
    expect(calls).toHaveLength(1);
  });

  it("stops after the page cap and answers false", async () => {
    const full = Array.from({ length: 100 }, (_, i) => i + 100_000);
    const { calls, impl } = fakeFetch(
      Array.from({ length: MAX_INSTALLATION_PAGES + 1 }, () =>
        installationsPage(full, 1_000_000),
      ),
    );
    await expect(
      githubInstallationAccess(credentials, impl).userCanAccessInstallation(
        USER_TOKEN,
        INSTALLATION_ID,
      ),
    ).resolves.toBe(false);
    expect(calls).toHaveLength(MAX_INSTALLATION_PAGES);
  });

  it("throws when GitHub answers an error for the installations list", async () => {
    const { impl } = fakeFetch([
      jsonResponse({ message: "Bad credentials" }, 401),
    ]);
    await expect(
      githubInstallationAccess(credentials, impl).userCanAccessInstallation(
        USER_TOKEN,
        INSTALLATION_ID,
      ),
    ).rejects.toThrow(/401/);
  });

  it("treats the user who owns a User installation as its admin", async () => {
    const { calls, impl } = fakeFetch([
      jsonResponse({ id: 99, login: "octo" }),
      jsonResponse({ id: 100, login: "someone-else" }),
    ]);
    const access = githubInstallationAccess(credentials, impl);
    const account = { id: 99, login: "octo", type: "User", avatar_url: null };

    await expect(
      access.userAdministersAccount(USER_TOKEN, account),
    ).resolves.toBe(true);
    await expect(
      access.userAdministersAccount(USER_TOKEN, account),
    ).resolves.toBe(false);
    expect(calls[0]?.url).toBe("https://api.github.com/user");
    expect(new Headers(calls[0]?.init.headers).get("authorization")).toBe(
      `Bearer ${USER_TOKEN}`,
    );
  });

  it("asks GitHub for the user's own membership role in an Organization", async () => {
    const { calls, impl } = fakeFetch([
      jsonResponse({ state: "active", role: "admin" }),
      jsonResponse({ state: "active", role: "member" }),
      jsonResponse({ state: "pending", role: "admin" }),
      jsonResponse({ message: "Not Found" }, 404),
      jsonResponse({ message: "Resource not accessible by integration" }, 403),
    ]);
    const access = githubInstallationAccess(credentials, impl);
    const ask = () =>
      access.userAdministersAccount(USER_TOKEN, installation.account);

    expect([
      await ask(),
      await ask(),
      await ask(),
      await ask(),
      await ask(),
    ]).toEqual([true, false, false, false, false]);
    expect(calls[0]?.url).toBe(
      "https://api.github.com/user/memberships/orgs/acme",
    );
  });

  it("throws when GitHub answers a server error for the admin check", async () => {
    const { impl } = fakeFetch([jsonResponse({ message: "boom" }, 500)]);
    await expect(
      githubInstallationAccess(credentials, impl).userAdministersAccount(
        USER_TOKEN,
        installation.account,
      ),
    ).rejects.toThrow(/500/);
  });
});
