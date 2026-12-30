import { describe, expect, it } from "vitest";
import {
  createStripeClient,
  StripeApiError,
  type StripeClient,
} from "../../supabase/functions/_shared/billing/stripe-api.ts";
import type { PendingUsageReport } from "../../supabase/functions/_shared/billing/usage-report.ts";
import type { ManagedComputeProvider } from "../../supabase/functions/_shared/remote/provider.ts";
import {
  type DeleteAccountDeps,
  type DeleteAccountStore,
  deleteAccount,
} from "../../supabase/functions/delete-account/lib.ts";

const ME = "11111111-1111-4111-8111-111111111111";
const OTHER = "22222222-2222-4222-8222-222222222222";

type Instance = {
  id: string;
  provider_kind: string;
  provider_resource_id: string | null;
};

function fakeStore(
  seed: {
    subscriptions?: string[];
    instances?: Instance[];
    linearToken?: string | null;
    lastOwnerOf?: { id: string; name: string }[];
    usage?: PendingUsageReport[];
    placements?: Record<
      string,
      {
        id: string;
        provider_kind: "boat";
        provider_resource_id: string | null;
      }[]
    >;
  } = {},
) {
  const log: string[] = [];
  const instances = [...(seed.instances ?? [])];
  const store: DeleteAccountStore = {
    async lastOwnedOrganizations() {
      return seed.lastOwnerOf ?? [];
    },
    async subscriptionsToCancel() {
      return seed.subscriptions ?? [];
    },
    async liveInstances() {
      return instances.filter((i) => !log.includes(`instance-deleted:${i.id}`));
    },
    async livePlacements(instanceId) {
      return seed.placements?.[instanceId] ?? [];
    },
    async markInstanceDeleted(id) {
      log.push(`instance-deleted:${id}`);
    },
    finalUsage() {
      return {
        async buildReports() {
          if (seed.usage) log.push("usage-built");
          return (seed.usage ?? []).length;
        },
        async pendingReports() {
          return (seed.usage ?? []).filter(
            (r) => !log.includes(`usage-sent:${r.identifier}`),
          );
        },
        async markSent(identifier: string) {
          log.push(`usage-sent:${identifier}`);
        },
        async markFailed(identifier: string) {
          log.push(`usage-failed:${identifier}`);
        },
        async markTerminal(identifier: string, status: string) {
          log.push(`usage-${status}:${identifier}`);
        },
      };
    },
    async linearAccessToken() {
      return seed.linearToken ?? null;
    },
    async deletePersonalInstallations() {
      log.push("installations-deleted");
    },
    async deleteUser() {
      log.push("user-deleted");
    },
  };
  return { store, log };
}

type StripeSub = { status: string } | "missing";

function fakeStripe(subs: Record<string, StripeSub>, failDelete = false) {
  const calls: string[] = [];
  const stripe: StripeClient = {
    async request<T>(method: string, path: string): Promise<T> {
      calls.push(`${method} ${path}`);
      const id = path.replace("/v1/subscriptions/", "");
      const sub = subs[id];
      if (sub === undefined || sub === "missing") {
        throw new StripeApiError(404, `No such subscription: '${id}'`);
      }
      if (method === "GET") return { id, status: sub.status } as T;
      if (method === "DELETE") {
        if (failDelete) throw new StripeApiError(500, "Stripe is down");
        sub.status = "canceled";
        return { id, status: "canceled" } as T;
      }
      throw new Error(`unexpected Stripe call ${method} ${path}`);
    },
  };
  return { stripe, calls };
}

function fakeProvider(failDelete = false) {
  const deleted: string[] = [];
  const unexpected = () =>
    Promise.reject(new Error("delete-account only deletes machines"));
  const provider: ManagedComputeProvider = {
    createInstance: unexpected,
    getInstance: unexpected,
    wakeInstance: unexpected,
    stopInstance: unexpected,
    replaceInstance: unexpected,
    async deleteInstance(providerId) {
      if (failDelete) throw new Error("provider unavailable");
      deleted.push(providerId);
    },
    execOnMachine: unexpected,
    ensureService: unexpected,
  };
  return { provider, deleted };
}

// A Supabase access token's shape: amr holds when the session signed in.
// deleteAccount reads it only after verifyUser has checked the token.
function accessToken(claims: Record<string, unknown>): string {
  const part = (value: unknown) =>
    Buffer.from(JSON.stringify(value)).toString("base64url");
  return `${part({ alg: "HS256", typ: "JWT" })}.${part({ sub: ME, ...claims })}.sig`;
}

function signedInSecondsAgo(seconds: number): string {
  const now = Math.floor(Date.now() / 1000);
  return accessToken({
    iat: now,
    amr: [{ method: "password", timestamp: now - seconds }],
  });
}

function deps(
  overrides: Partial<DeleteAccountDeps> & { store: DeleteAccountStore },
): DeleteAccountDeps {
  return {
    method: "POST",
    authorization: `Bearer ${signedInSecondsAgo(60)}`,
    verifyUser: async (token) => (token === "forged" ? null : { id: ME }),
    storeFor: () => overrides.store,
    stripe: fakeStripe({}).stripe,
    provider: () => fakeProvider().provider,
    revokeLinearToken: async () => {},
    ...overrides,
  };
}

describe("deleteAccount mid-migration", () => {
  it("deletes the candidate machine of an open migration, not only the active one", async () => {
    const { store, log } = fakeStore({
      instances: [
        {
          id: "inst-1",
          provider_kind: "boat",
          provider_resource_id: "m-active",
        },
      ],
      placements: {
        "inst-1": [
          {
            id: "pl-a",
            provider_kind: "boat",
            provider_resource_id: "m-active",
          },
          {
            id: "pl-b",
            provider_kind: "boat",
            provider_resource_id: "m-candidate",
          },
        ],
      },
    });
    const { provider, deleted } = fakeProvider();
    const result = await deleteAccount(
      deps({ store, provider: () => provider }),
    );
    expect(result.status).toBe(200);
    expect(deleted.sort()).toEqual(["m-active", "m-candidate"]);
    expect(log).toContain("instance-deleted:inst-1");
  });
});

describe("deleteAccount authorization", () => {
  it("rejects a request without a bearer token", async () => {
    const { store, log } = fakeStore();
    const result = await deleteAccount(deps({ store, authorization: null }));
    expect(result.status).toBe(401);
    expect(log).toEqual([]);
  });

  it("rejects a token that does not verify", async () => {
    const { store, log } = fakeStore();
    const result = await deleteAccount(
      deps({ store, authorization: "Bearer forged" }),
    );
    expect(result.status).toBe(401);
    expect(log).toEqual([]);
  });

  it.each([
    ["signed in 11 minutes ago", signedInSecondsAgo(11 * 60)],
    [
      "refreshed just now, but signed in a day ago",
      accessToken({
        iat: Math.floor(Date.now() / 1000),
        amr: [
          { method: "otp", timestamp: Math.floor(Date.now() / 1000) - 86_400 },
        ],
      }),
    ],
    [
      "without a sign-in time",
      accessToken({ iat: Math.floor(Date.now() / 1000) }),
    ],
  ])("asks for a fresh sign-in for a session %s", async (_case, token) => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a"] });
    const { stripe, calls } = fakeStripe({ sub_a: { status: "active" } });
    const result = await deleteAccount(
      deps({ store, stripe, authorization: `Bearer ${token}` }),
    );
    expect(result).toEqual({
      status: 403,
      body: {
        error: expect.stringContaining("sign in again"),
        code: "reauthentication_required",
      },
    });
    expect(calls).toEqual([]);
    expect(log).toEqual([]);
  });

  it("rejects methods other than POST", async () => {
    const { store, log } = fakeStore();
    const result = await deleteAccount(deps({ store, method: "GET" }));
    expect(result.status).toBe(405);
    expect(log).toEqual([]);
  });

  it("deletes the user the token names, whatever the body says", async () => {
    const { store, log } = fakeStore();
    const storesFor: string[] = [];
    const result = await deleteAccount(
      deps({
        store,
        body: { user_id: OTHER },
        storeFor: (userId) => {
          storesFor.push(userId);
          return store;
        },
      }),
    );
    expect(result).toEqual({ status: 200, body: { deleted: true } });
    expect(storesFor).toEqual([ME]);
    expect(log).toContain("user-deleted");
  });
});

describe("deleteAccount organization ownership", () => {
  it("refuses while the user is the last owner of any organization", async () => {
    const { store, log } = fakeStore({
      subscriptions: ["sub_a"],
      instances: [
        {
          id: "inst-1",
          provider_kind: "boat",
          provider_resource_id: "dev-treq-1",
        },
      ],
      linearToken: "lin_oauth_abc",
      lastOwnerOf: [
        { id: "org-1", name: "Acme" },
        { id: "org-2", name: "Globex" },
      ],
    });
    const { stripe, calls } = fakeStripe({ sub_a: { status: "active" } });
    const { provider, deleted } = fakeProvider();
    const revoked: string[] = [];
    const result = await deleteAccount(
      deps({
        store,
        stripe,
        provider: () => provider,
        revokeLinearToken: async (token) => {
          revoked.push(token);
        },
      }),
    );
    expect(result).toEqual({
      status: 409,
      body: {
        error:
          "You are the last owner of Acme, Globex. Make another member an owner, or delete the organization, before deleting your account.",
        code: "last_owner",
        organizations: [
          { id: "org-1", name: "Acme" },
          { id: "org-2", name: "Globex" },
        ],
      },
    });
    expect(calls).toEqual([]);
    expect(deleted).toEqual([]);
    expect(revoked).toEqual([]);
    expect(log).toEqual([]);
  });
});

describe("deleteAccount cleanup", () => {
  it("cancels live subscriptions immediately before deleting the user", async () => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a", "sub_b"] });
    const { stripe, calls } = fakeStripe({
      sub_a: { status: "active" },
      sub_b: { status: "trialing" },
    });
    const result = await deleteAccount(deps({ store, stripe }));
    expect(result.status).toBe(200);
    expect(calls).toEqual([
      "GET /v1/subscriptions/sub_a",
      "DELETE /v1/subscriptions/sub_a",
      "GET /v1/subscriptions/sub_b",
      "DELETE /v1/subscriptions/sub_b",
    ]);
    expect(log.at(-1)).toBe("user-deleted");
  });

  it("skips subscriptions Stripe already ended or no longer has", async () => {
    const { store } = fakeStore({ subscriptions: ["sub_done", "sub_gone"] });
    const { stripe, calls } = fakeStripe({
      sub_done: { status: "canceled" },
      sub_gone: "missing",
    });
    const result = await deleteAccount(deps({ store, stripe }));
    expect(result.status).toBe(200);
    expect(calls).toEqual([
      "GET /v1/subscriptions/sub_done",
      "GET /v1/subscriptions/sub_gone",
    ]);
  });

  it("keeps the account when Stripe fails to cancel", async () => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a"] });
    const { stripe } = fakeStripe({ sub_a: { status: "active" } }, true);
    const { provider, deleted } = fakeProvider();
    const result = await deleteAccount(
      deps({ store, stripe, provider: () => provider }),
    );
    expect(result.status).toBe(502);
    expect(log).toEqual([]);
    expect(deleted).toEqual([]);
  });

  it("keeps the account when it has a subscription and Stripe is not configured", async () => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a"] });
    const result = await deleteAccount(deps({ store, stripe: null }));
    expect(result.status).toBe(500);
    expect(log).toEqual([]);
  });

  it("deletes the account without Stripe when there is nothing to cancel", async () => {
    const { store, log } = fakeStore();
    const result = await deleteAccount(deps({ store, stripe: null }));
    expect(result.status).toBe(200);
    expect(log).toContain("user-deleted");
  });

  it("destroys cloud workspace machines and marks them deleted", async () => {
    const { store, log } = fakeStore({
      instances: [
        {
          id: "inst-1",
          provider_kind: "boat",
          provider_resource_id: "dev-treq-1",
        },
        { id: "inst-2", provider_kind: "boat", provider_resource_id: null },
      ],
    });
    const { provider, deleted } = fakeProvider();
    const result = await deleteAccount(
      deps({ store, provider: () => provider }),
    );
    expect(result.status).toBe(200);
    expect(deleted).toEqual(["dev-treq-1"]);
    expect(log).toEqual([
      "instance-deleted:inst-1",
      "instance-deleted:inst-2",
      "installations-deleted",
      "user-deleted",
    ]);
  });

  it("destroys each machine through its own provider", async () => {
    const { store } = fakeStore({
      instances: [
        { id: "inst-1", provider_kind: "boat", provider_resource_id: "boat-1" },
        {
          id: "inst-2",
          provider_kind: "daytona",
          provider_resource_id: "daytona-1",
        },
      ],
    });
    const { provider, deleted } = fakeProvider();
    const kinds: string[] = [];
    const result = await deleteAccount(
      deps({
        store,
        provider: (kind) => {
          kinds.push(kind);
          return provider;
        },
      }),
    );
    expect(result.status).toBe(200);
    expect(kinds).toEqual(["boat", "daytona"]);
    expect(deleted).toEqual(["boat-1", "daytona-1"]);
  });

  it("keeps the account when a machine cannot be destroyed", async () => {
    const { store, log } = fakeStore({
      instances: [
        {
          id: "inst-1",
          provider_kind: "boat",
          provider_resource_id: "dev-treq-1",
        },
      ],
    });
    const { provider } = fakeProvider(true);
    const result = await deleteAccount(
      deps({ store, provider: () => provider }),
    );
    expect(result.status).toBe(502);
    expect(log).toEqual([]);
  });

  it("revokes the Linear token before deleting the user", async () => {
    const { store, log } = fakeStore({ linearToken: "lin_oauth_abc" });
    const revoked: string[] = [];
    const result = await deleteAccount(
      deps({
        store,
        revokeLinearToken: async (token) => {
          revoked.push(token);
          log.push("linear-revoked");
        },
      }),
    );
    expect(result.status).toBe(200);
    expect(revoked).toEqual(["lin_oauth_abc"]);
    expect(log).toEqual([
      "linear-revoked",
      "installations-deleted",
      "user-deleted",
    ]);
  });

  it("still deletes the account when Linear revocation fails", async () => {
    const { store, log } = fakeStore({ linearToken: "lin_oauth_abc" });
    const result = await deleteAccount(
      deps({
        store,
        revokeLinearToken: async () => {
          throw new Error("linear down");
        },
      }),
    );
    expect(result.status).toBe(200);
    expect(log).toContain("user-deleted");
  });

  it("finishes the deletion on a retry after an earlier failure", async () => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a"] });
    const subs = { sub_a: { status: "active" } };
    const failing = fakeStripe(subs, true);
    expect(
      (await deleteAccount(deps({ store, stripe: failing.stripe }))).status,
    ).toBe(502);

    const working = fakeStripe(subs);
    const retry = await deleteAccount(deps({ store, stripe: working.stripe }));
    expect(retry.status).toBe(200);
    expect(log).toEqual(["installations-deleted", "user-deleted"]);
  });
});

describe("deleteAccount final invoice", () => {
  // Cloud usage is metered on the Pro subscription. Without invoice_now,
  // Stripe drops the period's un-invoiced usage when it cancels.
  it("cancels with invoice_now so metered usage is billed", async () => {
    const { store } = fakeStore({ subscriptions: ["sub_a"] });
    const params: Array<[string, unknown]> = [];
    const stripe: StripeClient = {
      async request<T>(method: string, path: string, p?: unknown): Promise<T> {
        params.push([`${method} ${path}`, p]);
        return {
          id: "sub_a",
          status: method === "GET" ? "active" : "canceled",
        } as T;
      },
    };
    const result = await deleteAccount(deps({ store, stripe }));
    expect(result.status).toBe(200);
    expect(params.find(([c]) => c.startsWith("DELETE"))).toEqual([
      "DELETE /v1/subscriptions/sub_a",
      { invoice_now: true },
    ]);
  });
});

describe("deleteAccount final usage", () => {
  const usage = [
    {
      identifier: `${ME}:2026-11-02T10`,
      owner_user_id: ME,
      hour: "2026-11-02T10:00:00Z",
      billed_nanousd: 2_500_000_000,
      stripe_customer_id: "cus_me",
      created_at: "2026-11-02T11:00:00Z",
      attempts: 0,
    },
  ];

  // Usage not yet sent would be cascade-deleted with the user, and the
  // cancel's final invoice only bills what the meter already has.
  it("stops machines, sends the remaining usage, then cancels", async () => {
    const { store, log } = fakeStore({
      subscriptions: ["sub_a"],
      instances: [
        { id: "inst-1", provider_kind: "boat", provider_resource_id: "vm-1" },
      ],
      usage,
    });
    const calls: string[] = [];
    const stripe: StripeClient = {
      async request<T>(
        method: string,
        path: string,
        params?: Record<string, unknown>,
      ): Promise<T> {
        calls.push(
          `${method} ${path}${params?.identifier ? ` ${params.identifier}` : ""}`,
        );
        log.push(`stripe:${method} ${path}`);
        return {
          id: "sub_a",
          status: method === "GET" ? "active" : "canceled",
        } as T;
      },
    };
    const result = await deleteAccount(
      deps({ store, stripe, usageReporting: { enabled: true } }),
    );
    expect(result.status).toBe(200);
    expect(calls).toContain(
      `POST /v1/billing/meter_events ${ME}:2026-11-02T10`,
    );
    const order = (entry: string) => log.indexOf(entry);
    expect(order("instance-deleted:inst-1")).toBeLessThan(order("usage-built"));
    expect(order(`usage-sent:${ME}:2026-11-02T10`)).toBeLessThan(
      order("stripe:DELETE /v1/subscriptions/sub_a"),
    );
    expect(log.at(-1)).toBe("user-deleted");
  });

  it("keeps the account when the remaining usage cannot be sent", async () => {
    const { store, log } = fakeStore({ subscriptions: ["sub_a"], usage });
    const stripe: StripeClient = {
      async request<T>(method: string, path: string): Promise<T> {
        if (path === "/v1/billing/meter_events")
          throw new StripeApiError(500, "Stripe is down");
        return {
          id: "sub_a",
          status: method === "GET" ? "active" : "canceled",
        } as T;
      },
    };
    const result = await deleteAccount(
      deps({ store, stripe, usageReporting: { enabled: true } }),
    );
    expect(result.status).toBe(502);
    expect(log).not.toContain("user-deleted");
  });
});

describe("createStripeClient DELETE", () => {
  it("sends DELETE without a body", async () => {
    const seen: { url: string; init: RequestInit }[] = [];
    const fetchImpl: typeof fetch = async (input, init) => {
      seen.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify({ id: "sub_a", status: "canceled" }));
    };
    const client = createStripeClient("sk_test", fetchImpl);
    await client.request("DELETE", "/v1/subscriptions/sub_a");
    expect(seen[0]?.url).toBe("https://api.stripe.com/v1/subscriptions/sub_a");
    expect(seen[0]?.init.method).toBe("DELETE");
    expect(seen[0]?.init.body).toBeUndefined();
  });
});
