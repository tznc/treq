// remote-admin's key check (admin-auth.ts): each operator has a key, stored
// as its SHA-256, and the key names the operator; the single shared key
// still works only while no operator keys are configured.
//
// Run with: `deno test supabase/functions/tests/remote_admin_auth.test.ts`

import { assert, assertEquals } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { authenticateAdmin, sha256Hex } from "../_shared/remote/admin-auth.ts";

const env = (vars: Record<string, string>) => (name: string) => vars[name];

Deno.test("an operator key names its operator, whatever the body claims", async () => {
  const keys = JSON.stringify({ alice: await sha256Hex("alice-key"), scheduler: await sha256Hex("cron-key") });
  const get = env({ REMOTE_ADMIN_OPERATOR_KEYS: keys, REMOTE_ADMIN_API_KEY: "cron-key" });

  assertEquals(await authenticateAdmin("alice-key", get), { operatorId: "alice" });
  assertEquals(await authenticateAdmin("cron-key", get), { operatorId: "scheduler" });
  assertEquals(await authenticateAdmin("bob-key", get), null);
  assertEquals(await authenticateAdmin("", get), null);
});

Deno.test("the shared key works only while no operator keys are configured", async () => {
  assertEquals(await authenticateAdmin("shared", env({ REMOTE_ADMIN_API_KEY: "shared" })), { operatorId: null });
  assertEquals(await authenticateAdmin("other", env({ REMOTE_ADMIN_API_KEY: "shared" })), null);
  assertEquals(await authenticateAdmin("", env({})), null);
  const keys = JSON.stringify({ alice: await sha256Hex("alice-key") });
  assertEquals(await authenticateAdmin("shared", env({ REMOTE_ADMIN_OPERATOR_KEYS: keys, REMOTE_ADMIN_API_KEY: "shared" })), null);
});

Deno.test("a malformed operator key map lets nobody in", async () => {
  for (const bad of ["not json", "[]", JSON.stringify({ alice: "abc" }), JSON.stringify({ "": await sha256Hex("k") })]) {
    assertEquals(await authenticateAdmin("k", env({ REMOTE_ADMIN_OPERATOR_KEYS: bad, REMOTE_ADMIN_API_KEY: "k" })), null);
  }
});

Deno.test("remote-admin sends no CORS allow-origin header", async () => {
  const source = await Deno.readTextFile(new URL("../remote-admin/index.ts", import.meta.url));
  assert(!source.includes("Access-Control-Allow-Origin"));
});
