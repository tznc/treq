// Applies verified GitHub webhook payloads: upserts the directly observable
// GitHub facts (installation and repository rows) with fast, idempotent DB
// writes.

import type { SupabaseClient } from "npm:@supabase/supabase-js@2.95.3";

// ── Payload shapes ───────────────────────────────────────────────────────────

// Only the fields this module reads; GitHub sends far more.
export interface GitHubRepositoryPayload {
  id: number;
  name: string;
  full_name: string;
  private?: boolean;
  default_branch?: string;
}

export interface GitHubWebhookPayload {
  action?: string;
  installation?: {
    id: number;
    app_id: number;
    account: { login: string; type: string; avatar_url?: string | null };
  };
  repositories?: GitHubRepositoryPayload[];
  repositories_added?: GitHubRepositoryPayload[];
  repositories_removed?: { id: number }[];
  repository?: { id: number };
}

// ── Delivery receipts ────────────────────────────────────────────────────────

export type DeliveryReceipt = {
  delivery_id: string;
  event_name: string;
  action: string | null;
  installation_id: number | null;
  repository_id: number | null;
  payload_hash: string;
};

/**
 * Records a verified delivery in github_webhook_receipts and says what to do
 * with it: "process" a new delivery (or one an earlier attempt did not
 * finish), skip a "duplicate" redelivery, or refuse a "conflict" (the same
 * delivery id with another body). Throws when the database fails.
 *
 * GitHub signs only the body, so anyone holding a captured delivery can
 * resend it under a new X-GitHub-Delivery id. A body already received under
 * another id is therefore a duplicate too; GitHub's own redeliveries keep
 * their id. Its payload carries no signed time, so there is no age check.
 */
export async function recordDelivery(
  supabase: SupabaseClient,
  receipt: DeliveryReceipt,
): Promise<"process" | "duplicate" | "conflict"> {
  const { data: seen, error: seenError } = await supabase
    .from("github_webhook_receipts")
    .select("delivery_id")
    .eq("payload_hash", receipt.payload_hash)
    .neq("delivery_id", receipt.delivery_id)
    .limit(1);
  if (seenError) throw new Error(`receipt lookup failed: ${seenError.message}`);
  if (seen && seen.length > 0) {
    console.error(
      JSON.stringify({
        level: "security",
        message: "payload replayed under a new delivery id",
        github_delivery_id: receipt.delivery_id,
        first_delivery_id: seen[0]?.delivery_id,
        event: receipt.event_name,
      }),
    );
    return "duplicate";
  }

  const { error: insertError } = await supabase
    .from("github_webhook_receipts")
    .insert(receipt);
  if (!insertError) return "process";
  if (insertError.code !== "23505") {
    throw new Error(`receipt insert failed: ${insertError.message}`);
  }
  const { data: existing } = await supabase
    .from("github_webhook_receipts")
    .select("payload_hash, accepted_at")
    .eq("delivery_id", receipt.delivery_id)
    .maybeSingle();
  if (existing && existing.payload_hash !== receipt.payload_hash) {
    return "conflict";
  }
  // A receipt whose earlier attempt failed before acceptance is processed
  // again.
  return existing?.accepted_at ? "duplicate" : "process";
}

// ── Directly observable GitHub facts ─────────────────────────────────────────

export async function applyInstallationFacts(
  supabase: SupabaseClient,
  event: string,
  payload: GitHubWebhookPayload,
): Promise<void> {
  const installation = payload.installation;
  const action = payload.action as string;
  if (!installation) return;

  if (event === "installation") {
    if (action === "deleted") {
      const { error } = await supabase
        .from("github_app_installations")
        .delete()
        .eq("id", installation.id);
      if (error) throw new Error(`deleting installation: ${error.message}`);
      return;
    }
    if (action === "suspend") {
      const { error } = await supabase
        .from("github_app_installations")
        .update({
          suspended_at: new Date().toISOString(),
          updated_at: new Date().toISOString(),
        })
        .eq("id", installation.id);
      if (error) throw new Error(`suspending installation: ${error.message}`);
      return;
    }
    if (action === "unsuspend") {
      const { error } = await supabase
        .from("github_app_installations")
        .update({ suspended_at: null, updated_at: new Date().toISOString() })
        .eq("id", installation.id);
      if (error) throw new Error(`unsuspending installation: ${error.message}`);
      return;
    }

    // created / new_permissions_accepted. Deliberately NOT setting
    // linked_user_id here: linking to a Treq user happens only through the
    // authenticated installation-intent flow.
    const { error } = await supabase.from("github_app_installations").upsert(
      {
        id: installation.id,
        account_login: installation.account.login,
        account_type: installation.account.type,
        account_avatar_url: installation.account.avatar_url ?? null,
        app_id: installation.app_id,
        updated_at: new Date().toISOString(),
      },
      { onConflict: "id" },
    );
    if (error) throw new Error(`saving installation: ${error.message}`);
    await upsertRepos(supabase, installation.id, payload.repositories ?? []);
  }

  if (event === "installation_repositories") {
    await upsertRepos(supabase, installation.id, payload.repositories_added ?? []);
    const removed = (payload.repositories_removed ?? []).map((r) => r.id);
    if (removed.length > 0) {
      const { error } = await supabase.from("github_repositories").delete().in("id", removed);
      if (error) throw new Error(`removing repositories: ${error.message}`);
    }
  }
}

async function upsertRepos(
  supabase: SupabaseClient,
  installationId: number,
  repos: GitHubRepositoryPayload[],
): Promise<void> {
  if (repos.length === 0) return;
  const { error } = await supabase.from("github_repositories").upsert(
    repos.map((r) => ({
      id: r.id,
      installation_id: installationId,
      owner: r.full_name.split("/")[0],
      name: r.name,
      full_name: r.full_name,
      private: r.private ?? false,
      default_branch: r.default_branch ?? "main",
      updated_at: new Date().toISOString(),
    })),
    { onConflict: "id" },
  );
  if (error) throw new Error(`saving repositories: ${error.message}`);
}
