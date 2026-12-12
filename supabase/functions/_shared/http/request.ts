// Request plumbing for the Edge Functions a signed-in user calls.

import { createClient, type SupabaseClient, type User } from "npm:@supabase/supabase-js@2.95.3";
import { corsHeaders, json } from "./json.ts";

type Env = (key: string) => string | undefined;
const denoEnv: Env = (key) => Deno.env.get(key);

/** Answers the CORS preflight and refuses every method but POST, so `handler` sees only POSTs. */
export function postOnly(handler: (req: Request) => Promise<Response>): (req: Request) => Promise<Response> {
  return async (req) => {
    if (req.method === "OPTIONS") return new Response(null, { headers: corsHeaders, status: 204 });
    if (req.method !== "POST") return json({ error: "Method not allowed", code: "method_not_allowed" }, 405);
    return await handler(req);
  };
}

export interface SignedInUser {
  user: User;
  /** A client that acts as the caller, so RLS applies. */
  userClient: SupabaseClient;
}

/** The caller's user from its bearer JWT, or a 401 response to return as is. */
export async function requireUser(req: Request, env: Env = denoEnv, fetchImpl?: typeof fetch): Promise<SignedInUser | Response> {
  const unauthorized = () => json({ error: "Unauthorized", code: "unauthorized" }, 401);
  const token = (req.headers.get("authorization") ?? "").replace(/^Bearer\s+/i, "");
  if (!token) return unauthorized();
  // A server holds no session of its own, so nothing to persist or refresh.
  const userClient = createClient(env("SUPABASE_URL") ?? "", env("SUPABASE_ANON_KEY") ?? "", {
    auth: { autoRefreshToken: false, persistSession: false },
    global: { headers: { Authorization: `Bearer ${token}` }, ...(fetchImpl ? { fetch: fetchImpl } : {}) },
  });
  const { data: { user }, error } = await userClient.auth.getUser();
  if (error || !user) return unauthorized();
  return { user, userClient };
}

/** A service-role client, which bypasses RLS: scope every query to the caller yourself. */
export function serviceClient(env: Env = denoEnv): SupabaseClient {
  return createClient(env("SUPABASE_URL") ?? "", env("SUPABASE_SERVICE_ROLE_KEY") ?? "");
}
