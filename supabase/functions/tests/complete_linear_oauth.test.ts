// complete-linear-oauth requires Pro, like create-linear-oauth-intent: a
// Free user's completion is refused before the intent is consumed or a
// Linear token is stored. index.ts is loaded with Deno.serve captured and
// fetch answering for Supabase, so no network is used.

import { assertEquals } from "https://deno.land/std@0.224.0/assert/mod.ts";

type Handler = (req: Request) => Promise<Response>;

async function loadHandler(): Promise<Handler> {
  Deno.env.set("SUPABASE_URL", "http://supabase.test");
  Deno.env.set("SUPABASE_ANON_KEY", "anon-key");
  Deno.env.set("SUPABASE_SERVICE_ROLE_KEY", "service-key");
  Deno.env.set("LINEAR_CLIENT_ID", "linear-client");
  Deno.env.set("LINEAR_CLIENT_SECRET", "linear-secret");
  let handler: Handler | null = null;
  const deno = Deno as unknown as { serve: unknown };
  const serve = deno.serve;
  deno.serve = (h: Handler) => {
    handler = h;
  };
  try {
    await import("../complete-linear-oauth/index.ts");
  } finally {
    deno.serve = serve;
  }
  if (!handler) throw new Error("index.ts did not call Deno.serve");
  return handler;
}

Deno.test("complete-linear-oauth refuses a Free user before using the intent", async () => {
  const handler = await loadHandler();
  const requests: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (input: string | URL | Request) => {
    const url = new URL(input instanceof Request ? input.url : input);
    requests.push(url.pathname);
    const body = url.pathname === "/auth/v1/user"
      ? { id: "user-1", aud: "authenticated", role: "authenticated" }
      : url.pathname === "/rest/v1/rpc/has_pro"
      ? false
      : null;
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      }),
    );
  };
  try {
    const response = await handler(
      new Request("http://functions.test/complete-linear-oauth", {
        method: "POST",
        headers: { Authorization: "Bearer user-jwt" },
        body: JSON.stringify({ code: "linear-code", state: "state-1" }),
      }),
    );
    assertEquals(response.status, 402);
    assertEquals((await response.json()).code, "pro_required");
    assertEquals(requests, ["/auth/v1/user", "/rest/v1/rpc/has_pro"]);
  } finally {
    globalThis.fetch = realFetch;
  }
});
