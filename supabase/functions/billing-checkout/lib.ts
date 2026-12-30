// Request logic for billing-checkout, free of Deno and Supabase imports so it
// runs under the unit tests and service-qa. index.ts verifies the user's JWT
// and supplies the stores and Stripe client.
//
// Pro is bought by and for the signed-in user. Team is bought by an owner of
// an organization, for the organization: the organization is the Stripe
// customer's owner and the subscription's owner, so every member gets Pro.

import {
  type BillingOwnerType,
  buildCheckoutSessionParams,
  parseCheckoutBody,
} from "../_shared/billing/checkout.ts";
import {
  type BillingPlan,
  DEFAULT_USAGE_PRICE_LOOKUP_KEY,
  LOOKUP_KEY_BY_PLAN,
} from "../_shared/billing/plans.ts";
import type {
  BillingStore,
  OrganizationBilling,
} from "../_shared/billing/store.ts";
import {
  StripeApiError,
  type StripeClient,
  type StripeParams,
} from "../_shared/billing/stripe-api.ts";
import { teamQuantity } from "../_shared/billing/team-seats.ts";

export type CheckoutDeps = {
  /** From auth.getUser(); email_confirmed_at is null until the email is verified. */
  user: { id: string; email?: string | null; email_confirmed_at?: string | null };
  /** The user's billing rows. */
  store: BillingStore;
  /** Needed for Team checkout. */
  organizations?: OrganizationBilling;
  stripe: StripeClient;
  webUrl: string;
  /** Lookup key of the metered usage price Pro carries. */
  usagePriceLookupKey?: string | undefined;
  /**
   * Internal test accounts: when the signed-in user's verified email equals
   * one of `emails` exactly, checkout applies `couponId` (a 100%-off coupon)
   * so plans can be tested in production without charges. An unverified
   * email does not count: anyone could sign up with an unclaimed address.
   */
  testCoupon?: { emails: string[]; couponId: string };
};

function testCouponFor(deps: CheckoutDeps): string | undefined {
  const t = deps.testCoupon;
  if (!t?.couponId || !deps.user.email || !deps.user.email_confirmed_at) {
    return undefined;
  }
  return t.emails.includes(deps.user.email) ? t.couponId : undefined;
}

export type CheckoutResult = { status: number; body: Record<string, unknown> };

const PLAN_NAMES: Readonly<Record<BillingPlan, string>> = {
  pro: "Pro",
  team: "Team",
};

type Owner = {
  type: BillingOwnerType;
  id: string;
  store: BillingStore;
  /** Units to buy: 1 for Pro, the member count for Team. */
  quantity: number;
};

// Returns the owner's Stripe customer, creating and recording one on first
// checkout. The idempotency key makes concurrent first checkouts share one
// Stripe customer. If they still diverge, billing_attach_customer keeps the
// first one recorded and the other stays unused in Stripe.
async function customerFor(owner: Owner, deps: CheckoutDeps) {
  const existing = await owner.store.getCustomer();
  if (existing) return existing;

  const params: StripeParams = {};
  // The email is for Stripe receipts only. Ownership never depends on it.
  // An organization's customer is the team's billing account, shared by all
  // its owners, so the buyer's personal email stays off it: Checkout asks for
  // a billing email, and any owner changes it in Manage billing.
  if (owner.type === "user" && deps.user.email) params.email = deps.user.email;
  params["metadata[owner_type]"] = owner.type;
  params["metadata[owner_id]"] = owner.id;
  const created = await deps.stripe.request<{ id: string }>(
    "POST",
    "/v1/customers",
    params,
    { idempotencyKey: `treq-customer-${owner.type}-${owner.id}` },
  );
  await owner.store.attachCustomer(created.id);
  const recorded = await owner.store.getCustomer();
  if (!recorded) throw new Error("billing customer was not recorded");
  return recorded;
}

// Stripe statuses that mean the customer already has, or is about to have,
// this plan. The webhook may not have recorded it yet, so hasPro() alone
// lets two tabs each start a paid subscription.
const LIVE_STATUSES: ReadonlySet<string> = new Set([
  "trialing",
  "active",
  "past_due",
  "incomplete",
  "unpaid",
  "paused",
]);

type StripeList<T> = { data?: T[] };
type StripeSubscription = {
  status?: string;
  items?: { data?: { price?: { lookup_key?: string | null } }[] };
};

async function hasLiveSubscription(
  customerId: string,
  plan: BillingPlan,
  stripe: StripeClient,
): Promise<boolean> {
  const subscriptions = await stripe.request<StripeList<StripeSubscription>>(
    "GET",
    "/v1/subscriptions",
    { customer: customerId, status: "all", limit: 100 },
  );
  return (subscriptions.data ?? []).some(
    (sub) =>
      LIVE_STATUSES.has(sub.status ?? "") &&
      (sub.items?.data ?? []).some(
        (item) => item.price?.lookup_key === LOOKUP_KEY_BY_PLAN[plan],
      ),
  );
}

// Only one checkout per customer stays payable: the newest. An older tab
// that is completed after this would otherwise start a second subscription.
async function expireOpenSessions(
  customerId: string,
  stripe: StripeClient,
): Promise<void> {
  const sessions = await stripe.request<StripeList<{ id: string }>>(
    "GET",
    "/v1/checkout/sessions",
    { customer: customerId, status: "open", limit: 100 },
  );
  for (const session of sessions.data ?? []) {
    await stripe.request(
      "POST",
      `/v1/checkout/sessions/${encodeURIComponent(session.id)}/expire`,
    );
  }
}

async function openSession(
  plan: BillingPlan,
  owner: Owner,
  deps: CheckoutDeps,
): Promise<CheckoutResult> {
  try {
    const customer = await customerFor(owner, deps);

    if (
      await hasLiveSubscription(customer.stripe_customer_id, plan, deps.stripe)
    ) {
      return {
        status: 409,
        body: {
          error: `A ${PLAN_NAMES[plan]} subscription is already being set up. Refresh in a minute, or use Manage billing.`,
        },
      };
    }
    await expireOpenSessions(customer.stripe_customer_id, deps.stripe);

    // Pro and Team both carry the metered usage price for cloud workspaces:
    // Team members' usage on the organization profile bills the organization.
    const usageKey = deps.usagePriceLookupKey ?? DEFAULT_USAGE_PRICE_LOOKUP_KEY;
    const query: StripeParams = { "lookup_keys[0]": LOOKUP_KEY_BY_PLAN[plan] };
    if (usageKey) query["lookup_keys[1]"] = usageKey;
    query.active = true;
    query.limit = usageKey ? 2 : 1;
    const prices = await deps.stripe.request<{
      data: { id: string; lookup_key?: string | null }[];
    }>("GET", "/v1/prices", query);
    const priceId = usageKey
      ? prices.data.find((p) => p.lookup_key === LOOKUP_KEY_BY_PLAN[plan])?.id
      : prices.data[0]?.id;
    const usagePriceId = usageKey
      ? prices.data.find((p) => p.lookup_key === usageKey)?.id
      : undefined;
    if (usageKey && !usagePriceId) {
      // Checkout still works. scripts/stripe/setup-usage-meter.ts adds the
      // price to subscriptions that lack it once the price exists.
      console.warn(
        `[billing-checkout] usage price '${usageKey}' is not configured`,
      );
    }
    if (!priceId) {
      return {
        status: 500,
        body: { error: `The ${PLAN_NAMES[plan]} price is not configured` },
      };
    }

    const session = await deps.stripe.request<{ url: string }>(
      "POST",
      "/v1/checkout/sessions",
      buildCheckoutSessionParams({
        customerId: customer.stripe_customer_id,
        priceId,
        ownerId: owner.id,
        ownerType: owner.type,
        webUrl: deps.webUrl,
        quantity: owner.quantity,
        usagePriceId,
        couponId: testCouponFor(deps),
      }),
    );
    return { status: 200, body: { url: session.url } };
  } catch (err) {
    if (err instanceof StripeApiError) {
      console.error(`[billing-checkout] Stripe ${err.status}: ${err.message}`);
      return { status: 502, body: { error: "Stripe request failed" } };
    }
    throw err;
  }
}

export async function createCheckout(
  body: unknown,
  deps: CheckoutDeps,
): Promise<CheckoutResult> {
  const parsed = parseCheckoutBody(body);
  if (!parsed.ok)
    return { status: parsed.status, body: { error: parsed.error } };

  if (parsed.plan === "team") {
    if (!deps.organizations)
      throw new Error("organization billing is not configured");
    if (!(await deps.organizations.canManageBilling(parsed.organizationId))) {
      return {
        status: 403,
        body: { error: "Only an owner or admin of this organization can buy Team." },
      };
    }
    const store = deps.organizations.store(parsed.organizationId);
    // One Team per organization. A second would bill twice.
    if (await store.hasPro()) {
      return {
        status: 409,
        body: {
          error:
            "This organization already has Team. Use Manage billing to change it.",
        },
      };
    }
    // Team's price is graduated, so buying one unit per member bills the
    // seats beyond the included five. Joins and leaves update it later.
    const members = await deps.organizations.memberCount(parsed.organizationId);
    return openSession(
      "team",
      {
        type: "organization",
        id: parsed.organizationId,
        store,
        quantity: teamQuantity(members),
      },
      deps,
    );
  }

  // One Pro subscription per user. A second one would bill twice.
  if (await deps.store.hasPro()) {
    return {
      status: 409,
      body: { error: "You already have Pro. Use Manage billing to change it." },
    };
  }
  return openSession(
    "pro",
    { type: "user", id: deps.user.id, store: deps.store, quantity: 1 },
    deps,
  );
}
