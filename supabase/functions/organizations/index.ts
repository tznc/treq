// Organizations and Team seats. Called by the web dashboard with the user's Supabase JWT.
// Body: { action, ... } where action is create, invite, accept,
// revoke_invite, remove_member, leave, promote_member, demote_owner, set_role,
// delete_organization or attach_installation. The logic lives in lib.ts and
// the rules in 028_organizations_team.sql and 029_organization_owners.sql.
// Env: WEB_URL for invite links (default https://treq.dev), and
// STRIPE_SECRET_KEY to keep Team's billed seats equal to its member count.

import { createStripeClient } from "../_shared/billing/stripe-api.ts";
import {
  syncTeamSeats,
  teamSeatsStoreFor,
} from "../_shared/billing/team-seats.ts";
import { handleOrganizationsRequest } from "./lib.ts";
import { json } from "../_shared/http/json.ts";
import { postOnly, requireUser, serviceClient } from "../_shared/http/request.ts";
import { errorMessage } from "../_shared/error-message.ts";

Deno.serve(postOnly(async (req) => {
  const auth = await requireUser(req);
  if (auth instanceof Response) return auth;
  const { user } = auth;

  let body: unknown;
  try {
    body = await req.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }

  const stripeKey = Deno.env.get("STRIPE_SECRET_KEY");
  const service = serviceClient();

  try {
    const result = await handleOrganizationsRequest(body, {
      userId: user.id,
      rpc: async (fn, args) => {
        const { data, error } = await service.rpc(fn, args);
        return { data, error };
      },
      webUrl: Deno.env.get("WEB_URL") ?? "https://treq.dev",
      syncSeats: stripeKey
        ? (organizationId) =>
            syncTeamSeats(organizationId, {
              store: teamSeatsStoreFor(service),
              stripe: createStripeClient(stripeKey),
            })
        : undefined,
    });
    return json(result.body, result.status);
  } catch (err) {
    console.error(
      "[organizations] failed:",
      errorMessage(err),
    );
    return json({ error: "Organization request failed" }, 500);
  }
}));
