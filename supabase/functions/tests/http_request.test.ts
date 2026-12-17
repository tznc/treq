// Unit tests for the request plumbing in _shared/http/request.ts. No network:
// the user client gets a fake fetch.

import { assert, assertEquals, assertInstanceOf } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { postOnly, requireUser } from "../_shared/http/request.ts";

const env = (key: string) => ({ SUPABASE_URL: "https://sb.example.invalid", SUPABASE_ANON_KEY: "anon" })[key];

function post(headers: Record<string, string> = {}): Request {
  return new Request("https://fn.example.invalid", { method: "POST", headers });
}

Deno.test("postOnly answers the CORS preflight without running the handler", async () => {
  let ran = false;
  const res = await postOnly(() => {
    ran = true;
    return Promise.resolve(new Response("ran"));
  })(new Request("https://fn.example.invalid", { method: "OPTIONS" }));
  assertEquals(res.status, 204);
  assertEquals(res.headers.get("Access-Control-Allow-Origin"), "*");
  assertEquals(ran, false);
});

Deno.test("postOnly refuses other methods with 405", async () => {
  const res = await postOnly(() => Promise.resolve(new Response("ran")))(new Request("https://fn.example.invalid"));
  assertEquals(res.status, 405);
  assertEquals((await res.json()).error, "Method not allowed");
});

Deno.test("postOnly passes a POST to the handler", async () => {
  const res = await postOnly(() => Promise.resolve(new Response("ran")))(post());
  assertEquals(await res.text(), "ran");
});

Deno.test("requireUser refuses a request with no bearer token without calling auth", async () => {
  let calls = 0;
  const fetchImpl: typeof fetch = () => {
    calls++;
    return Promise.resolve(new Response("{}"));
  };
  const res = await requireUser(post(), env, fetchImpl);
  assertInstanceOf(res, Response);
  assertEquals(res.status, 401);
  assertEquals(calls, 0);
});

Deno.test("requireUser refuses a token auth rejects", async () => {
  const fetchImpl: typeof fetch = () =>
    Promise.resolve(new Response(JSON.stringify({ code: 401, msg: "invalid JWT" }), { status: 401 }));
  const res = await requireUser(post({ authorization: "Bearer bad" }), env, fetchImpl);
  assertInstanceOf(res, Response);
  assertEquals(res.status, 401);
});

Deno.test("requireUser returns the user auth resolves for the caller's token", async () => {
  const seen: string[] = [];
  const fetchImpl: typeof fetch = (input, init) => {
    seen.push(`${new Request(input, init).url} ${new Headers(init?.headers).get("Authorization")}`);
    return Promise.resolve(new Response(JSON.stringify({ id: "u1", aud: "authenticated" })));
  };
  const res = await requireUser(post({ authorization: "Bearer good" }), env, fetchImpl);
  assert(!(res instanceof Response));
  assertEquals(res.user.id, "u1");
  assertEquals(seen, ["https://sb.example.invalid/auth/v1/user Bearer good"]);
});
