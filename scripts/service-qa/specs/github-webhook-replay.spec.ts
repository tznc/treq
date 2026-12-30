/**
 * github-webhook does not apply a captured, signed body replayed under a new
 * X-GitHub-Delivery id. GitHub's HMAC covers only the body, so the delivery
 * id header alone cannot tell a replay from a new event.
 *
 * Runs the function's receipt and apply steps (webhook-handlers.ts) in this
 * process against the local database, the way index.ts runs them after the
 * signature check: record the delivery, then apply it only on "process".
 */
import { createHash, randomUUID } from "node:crypto";
import { expect, it } from "@jest/globals";
import {
  applyInstallationFacts,
  recordDelivery,
} from "../../../supabase/functions/github-webhook/webhook-handlers";
import { getServiceClient } from "../clients";
import { recordOutcome } from "../record";

it("ignores a signed body replayed under a new delivery id", async () => {
  const admin = getServiceClient();
  const id = Math.floor(Math.random() * 1_000_000_000) + 6_000_000;
  const installation = {
    id,
    app_id: 1,
    account: { login: `sqa-replay-${id}`, type: "Organization" },
  };
  const deliveries: string[] = [];
  async function deliver(action: string, deliveryId = randomUUID()) {
    deliveries.push(deliveryId);
    const body = JSON.stringify({ action, installation, repositories: [] });
    const decision = await recordDelivery(admin, {
      delivery_id: deliveryId,
      event_name: "installation",
      action,
      installation_id: id,
      repository_id: null,
      payload_hash: createHash("sha256").update(body).digest("hex"),
    });
    if (decision === "process") {
      await applyInstallationFacts(admin, "installation", JSON.parse(body));
      await admin
        .from("github_webhook_receipts")
        .update({ accepted_at: new Date().toISOString() })
        .eq("delivery_id", deliveryId);
    }
    return decision;
  }
  const suspendedAt = async () =>
    (
      await admin
        .from("github_app_installations")
        .select("suspended_at")
        .eq("id", id)
        .single()
    ).data?.suspended_at ?? null;

  try {
    expect(await deliver("created")).toBe("process");
    const suspendId = randomUUID();
    expect(await deliver("suspend", suspendId)).toBe("process");
    expect(await suspendedAt()).not.toBeNull();
    expect(await deliver("unsuspend")).toBe("process");
    expect(await suspendedAt()).toBeNull();

    // The captured suspend body, signed by GitHub, under a fresh id.
    const replay = await deliver("suspend");
    expect(replay).toBe("duplicate");
    expect(await suspendedAt()).toBeNull();

    // GitHub's own redelivery keeps the delivery id: still a duplicate.
    const redelivery = await deliver("suspend", suspendId);
    expect(redelivery).toBe("duplicate");

    await recordOutcome("github-webhook-replay-01-new-delivery-id", {
      expectations: [
        "Installation created, suspend and unsuspend deliveries are processed and set, then clear, suspended_at.",
        "The same suspend body under a new X-GitHub-Delivery id is a duplicate, so the installation stays unsuspended.",
        "A redelivery with the original delivery id is still a duplicate.",
      ],
      details: { replay, redelivery },
    });
  } finally {
    await admin
      .from("github_webhook_receipts")
      .delete()
      .in("delivery_id", deliveries);
    await admin.from("github_app_installations").delete().eq("id", id);
  }
}, 60_000);
