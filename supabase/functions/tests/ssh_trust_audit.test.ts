// What remote-ssh-trust writes to the owner-readable audit trail: a
// client-reported cutoff only for the caller's own instance and endpoint,
// with a bounded reason (C-10), and provider errors scrubbed (C-11).
//
// Run with: `deno test supabase/functions/tests/ssh_trust_audit.test.ts`

import { assertEquals } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { CUTOFF_REASON_MAX, cutoffAuditEvent } from "../_shared/remote/audit.ts";

const owns = {
  instance: (id: string) => Promise.resolve(id === "mine"),
  endpoint: (id: string) => Promise.resolve(id === "my-ep"),
};

Deno.test("a cutoff naming the caller's own instance and endpoint is recorded", async () => {
  assertEquals(
    await cutoffAuditEvent({ reason: "key_revoked", instance_id: "mine", endpoint_id: "my-ep" }, "u1", owns),
    {
      ownerUserId: "u1",
      instanceId: "mine",
      endpointId: "my-ep",
      eventType: "certificate_cutoff_forced",
      detail: { reason: "key_revoked" },
      severity: "warning",
    },
  );
});

Deno.test("a cutoff naming another user's instance or endpoint is not recorded", async () => {
  assertEquals(await cutoffAuditEvent({ reason: "x", instance_id: "theirs" }, "u1", owns), null);
  assertEquals(await cutoffAuditEvent({ reason: "x", instance_id: "mine", endpoint_id: "their-ep" }, "u1", owns), null);
});

Deno.test("a cutoff reason is cut to a bounded length", async () => {
  const event = await cutoffAuditEvent({ reason: "r".repeat(100_000) }, "u1", owns);
  assertEquals((event?.detail?.reason as string).length, CUTOFF_REASON_MAX);
});

Deno.test("remote-ssh-trust stores no raw provider error", async () => {
  const source = await Deno.readTextFile(new URL("../remote-ssh-trust/index.ts", import.meta.url));
  // Audit details and operation rows are owner-readable: storedError() scrubs them.
  assertEquals(source.match(/(detail: \{ error: |errorMessage: )errorMessage\(/g), null);
});
