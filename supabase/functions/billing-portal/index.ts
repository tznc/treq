// Returns a Stripe customer portal URL for the signed-in user's customer, or
// with `organization_id` for an organization they own. Called by the web dashboard
// with the user's Supabase JWT. The logic lives in lib.ts.
// Env: STRIPE_SECRET_KEY, and WEB_URL for the return URL (default
// https://treq.dev).

import {
  billingStoreFor,
  organizationBillingFor,
} from "../_shared/billing/store.ts";
import { createStripeClient } from "../_shared/billing/stripe-api.ts";
import { json, jsonBodyOrNull } from "../_shared/http/json.ts";
import { postOnly, requireUser, serviceClient } from "../_shared/http/request.ts";
import { createPortal } from "./lib.ts";
import { errorMessage } from "../_shared/error-message.ts";

Deno.serve(postOnly(async (req) => {
  const auth = await requireUser(req);
  if (auth instanceof Response) return auth;
  const { user } = auth;

  const stripeKey = Deno.env.get("STRIPE_SECRET_KEY");
  if (!stripeKey) {
    console.error("[billing-portal] STRIPE_SECRET_KEY is not configured");
    return json({ error: "Billing is not configured" }, 500);
  }

  // An empty body opens the user's own portal.
  const body = (await jsonBodyOrNull(req)) as {
    organization_id?: unknown;
  } | null;

  const service = serviceClient();

  try {
    const result = await createPortal({
      store: billingStoreFor(service, user.id),
      organizations: organizationBillingFor(service, user.id),
      organizationId: body?.organization_id,
      stripe: createStripeClient(stripeKey),
      webUrl: Deno.env.get("WEB_URL") ?? "https://treq.dev",
    });
    return json(result.body, result.status);
  } catch (err) {
    console.error(
      "[billing-portal] failed:",
      errorMessage(err),
    );
    return json({ error: "Billing portal failed" }, 500);
  }
}));
