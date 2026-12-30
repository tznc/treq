// Creates a single-use Linear OAuth intent for the authenticated user and returns
// the opaque state to append to the Linear OAuth authorize URL. Only the
// SHA-256 hash of the state is stored. Requires Pro. The logic lives in
// lib.ts.

import { userHasPro } from "../_shared/billing/entitlement.ts";
import { createLinearOAuthIntent, linearIntentStore } from "./lib.ts";
import { json } from "../_shared/http/json.ts";
import { postOnly, requireUser, serviceClient } from "../_shared/http/request.ts";
import { errorMessage } from "../_shared/error-message.ts";

Deno.serve(postOnly(async (req) => {
  const auth = await requireUser(req);
  if (auth instanceof Response) return auth;
  const { user } = auth;

  const supabase = serviceClient();

  try {
    const result = await createLinearOAuthIntent({
      userId: user.id,
      hasPro: () => userHasPro(supabase, user.id),
      store: linearIntentStore(supabase),
      clientId: Deno.env.get("LINEAR_CLIENT_ID"),
      webUrl: Deno.env.get("WEB_URL") ?? "https://treq.dev",
    });
    return json(result.body, result.status);
  } catch (err) {
    console.error(
      "[create-linear-oauth-intent] failed:",
      errorMessage(err),
    );
    return json({ error: "Failed to create OAuth intent" }, 500);
  }
}));
