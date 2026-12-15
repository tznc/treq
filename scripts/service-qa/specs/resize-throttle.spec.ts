/**
 * Resize throttling (`remote-instance` resize) against the local database:
 * one resize per instance every RESIZE_INTERVAL_MIN, and none while the
 * instance keeps MAX_RETIRING_PLACEMENTS stopped source machines.
 *
 * Runs remote-instance/lib.ts in this process with the service-role client
 * and the in-memory LocalProvider.
 */
import { randomUUID } from "node:crypto";
import { expect, it } from "@jest/globals";
import { userHasPro } from "../../../supabase/functions/_shared/billing/entitlement";
import { LocalProvider } from "../../../supabase/functions/_shared/remote/local-provider";
import { handleRemoteInstanceAction } from "../../../supabase/functions/remote-instance/lib";
import { clearBilling, grantPro } from "../billing";
import { getServiceClient } from "../clients";
import { recordOutcome } from "../record";
import { createTestUser, deleteTestUser } from "../seed";

const admin = getServiceClient();

async function call(userId: string, action: string, body: Record<string, unknown> = {}) {
  const response = await handleRemoteInstanceAction(
    { action, idempotency_key: `${action}-${randomUUID()}`, ...body },
    {
      supabase: admin,
      ownerUserId: userId,
      correlationId: `sqa-${randomUUID()}`,
      hasPro: () => userHasPro(admin, userId),
      stub: true,
      provider: (kind) => new LocalProvider(kind),
    },
  );
  return { status: response.status, json: (await response.json()) as Record<string, unknown> };
}

it("throttles resizes per instance", async () => {
  const user = await createTestUser();
  try {
    await grantPro(admin, user.user.id);
    const ensured = await call(user.user.id, "ensure");
    expect(ensured.status).toBe(200);
    const instanceId = (ensured.json.instance as { instance_id: string }).instance_id;

    const first = await call(user.user.id, "resize", { instance_id: instanceId, tier_id: "m" });
    expect(first.status).toBe(202);
    // The stub's switch ends (rolled back) inline, so only the throttle can refuse the next.

    const soon = await call(user.user.id, "resize", { instance_id: instanceId, tier_id: "m" });
    expect(soon).toMatchObject({ status: 429, json: { code: "resize_rate_limited" } });
    expect(Number(soon.json.retry_after_sec)).toBeGreaterThan(0);

    // Ten minutes later: accepted with one old machine kept for undo, then
    // refused once two are kept.
    const keepOldMachines = async () => {
      await admin.from("sandbox_migrations")
        .update({ created_at: new Date(Date.now() - 11 * 60_000).toISOString() })
        .eq("instance_id", instanceId);
      await admin.from("remote_instance_placements")
        .update({ role: "retiring", retired_at: new Date().toISOString() })
        .eq("instance_id", instanceId).neq("role", "active");
    };
    await keepOldMachines();
    const later = await call(user.user.id, "resize", { instance_id: instanceId, tier_id: "m" });
    expect(later.status).toBe(202);
    await keepOldMachines();
    const { count: retiring } = await admin.from("remote_instance_placements")
      .select("id", { count: "exact", head: true }).eq("instance_id", instanceId).eq("role", "retiring");
    expect(retiring).toBe(2);
    const capped = await call(user.user.id, "resize", { instance_id: instanceId, tier_id: "m" });
    expect(capped).toMatchObject({ status: 429, json: { code: "resize_limit_reached" } });

    await recordOutcome("resize-throttle-01", {
      expectations: [
        "A resize right after another on the same instance answers 429 resize_rate_limited with retry_after_sec.",
        "After the interval a resize is accepted with one retiring source machine.",
        "With two retiring source machines the next resize answers 429 resize_limit_reached.",
      ],
      details: { instanceId, soon: soon.json, capped: capped.json },
    });
  } finally {
    await clearBilling(admin, [user.user.id]);
    await deleteTestUser(admin, user.user.id);
  }
});
