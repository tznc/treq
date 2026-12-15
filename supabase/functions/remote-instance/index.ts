// Edge function: managed compute instance lifecycle for Remote Development
// (docs/design/sandbox-provider-adapter.md).
//
// POST body: { action, idempotency_key?, region?, size_preset?, tier_id?,
//              acknowledged_data_loss? }
// action:
//   "ensure"       - provision lazily, idempotent (Goal 1 / "Provisioning trigger")
//   "status"       - read current instance + endpoint status
//   "wake"         - request a suspended instance resume
//   "reprovision"  - repair the existing machine in place
//   "delete"       - tear down the instance
//   "list_regions" - closed set of region codes
//   "list_sizes"   - closed set of size presets
//   "catalog"      - size tiers with their default machine type and hourly
//                    price per region (get_machine_catalog)
//   "resize"       - move to another size tier on a fresh machine
//                    (docs/design/sandbox-provider-adapter.md §6)
//   "register_repository" - record { instance_id, remote_path, remote_url }
//                    (a github.com repository on the machine); sandbox
//                    GitHub tokens are limited to these once any exist
//
// `ensure`, `wake` and `reprovision` require Pro and answer 402
// `pro_required` otherwise.
//
// Auth: user JWT in Authorization header. Every mutating action verifies the
// Supabase principal and that the instance (if referenced) belongs to them —
// per the PRD's "Edge Functions verify both the Supabase principal and
// resource ownership instead of relying only on client-supplied IDs."
//
// Provider credentials (Boat, Daytona tokens) are read from Edge Function
// secrets and never returned to the client. The request logic lives in
// lib.ts.

import { createClient } from "npm:@supabase/supabase-js@2.95.3";
import { userHasCloud } from "../_shared/billing/entitlement.ts";
import { spendStatusFor } from "../_shared/billing/spend-cap.ts";
import { correlationIdFromRequest } from "../_shared/remote/correlation.ts";
import { providerFor } from "../_shared/remote/provider-registry.ts";
import { placementProviders, supabaseByosStore } from "../_shared/remote/byos.ts";
import { rpc } from "../_shared/remote/db.ts";
import { isProviderStubEnabled } from "../_shared/remote/local-provider.ts";
import { corsHeaders, json } from "../_shared/http/json.ts";
import { handleRemoteInstanceAction } from "./lib.ts";
import type { CloudContext } from "../_shared/remote/instance-actions.ts";

Deno.serve(async (req) => {
  if (req.method === "OPTIONS")
    return new Response(null, { headers: corsHeaders, status: 204 });
  if (req.method !== "POST") return json({ error: "Method not allowed", code: "method_not_allowed" }, 405);

  const authHeader = req.headers.get("authorization") ?? "";
  const userToken = authHeader.replace(/^Bearer\s+/i, "");
  if (!userToken) return json({ error: "Unauthorized", code: "unauthorized" }, 401);

  const supabaseUrl = Deno.env.get("SUPABASE_URL") ?? "";
  const supabaseAnonKey = Deno.env.get("SUPABASE_ANON_KEY") ?? "";
  const supabaseServiceKey = Deno.env.get("SUPABASE_SERVICE_ROLE_KEY") ?? "";

  const supabaseUser = createClient(supabaseUrl, supabaseAnonKey, {
    global: { headers: { Authorization: `Bearer ${userToken}` } },
  });
  const {
    data: { user },
    error: authError,
  } = await supabaseUser.auth.getUser();
  if (authError || !user) return json({ error: "Unauthorized", code: "unauthorized" }, 401);

  let body: unknown;
  try {
    body = await req.json();
  } catch {
    return json({ error: "Invalid JSON", code: "invalid_json" }, 400);
  }

  const supabase = createClient(supabaseUrl, supabaseServiceKey);
  const stub = isProviderStubEnabled();
  return await handleRemoteInstanceAction(body, {
    supabase,
    ownerUserId: user.id,
    correlationId: correlationIdFromRequest(req),
    hasPro: () => userHasCloud(supabase, user.id),
    cloudContext: async () => (await rpc(supabase, "cloud_context_for", { p_user_id: user.id })) as CloudContext,
    spendStatus: () => spendStatusFor(supabase, user.id),
    stub,
    provider: placementProviders(supabase),
    byos: {
      canByos: async () => (await rpc(supabase, "can_byos", { p_user_id: user.id })) === true,
      store: supabaseByosStore(supabase, supabaseUser, user.id),
      build: (kind, credential) => providerFor(kind, undefined, credential),
    },
  });
});
