// Audit event helper for remote_audit_events, per the PRD's "Observability
// and audit" section. `detail` must never contain a provider token, CA key
// material, or repository content — callers pass only normalized lifecycle
// fields (region, size, generation, manifest version, provider request ids,
// readiness stage).

import type { SupabaseClient } from "npm:@supabase/supabase-js@2.95.3";

export type RemoteAuditEventType =
  | "instance_create_requested"
  | "instance_create_succeeded"
  | "instance_create_failed"
  | "instance_wake_requested"
  | "instance_wake_succeeded"
  | "instance_wake_failed"
  | "instance_replace_requested"
  | "instance_replace_succeeded"
  | "instance_replace_failed"
  | "instance_delete_requested"
  | "instance_delete_succeeded"
  | "instance_delete_failed"
  | "host_key_registered"
  | "host_key_rotated"
  | "host_keyscan_failed"
  | "readiness_stage_failed"
  | "client_key_registered"
  | "client_key_revoked"
  | "certificate_issued"
  | "certificate_issue_failed"
  // Silent renewal while the session is active (PRD "SSH identity and
  // certificates" > "Silent renewal while the session is active"): the same
  // signing path as the initial issuance, distinguished here so a renewal
  // shows up distinctly from first issuance in the audit trail.
  | "certificate_renewed"
  | "certificate_renewal_failed"
  // Hard cutoff on revocation or expiry (PRD "Hard cutoff on revocation or
  // expiry"): the desktop client reports a forced cutoff so it is
  // correlatable in the same audit trail as the revocation or lapse that
  // caused it, even though the cutoff itself happens client-side.
  | "certificate_cutoff_forced"
  | "authorized_key_installed"
  | "authorized_key_removed"
  | "ca_trust_installed"
  | "ca_trust_install_failed"
  | "admin_client_key_revoked"
  | "admin_instance_recovered"
  // The owner's Pro ended:
  // the lapse sweep stops the instance, deletes it after 30 days, or clears
  // the lapse when Pro returns. See `lapse-sweep.ts`.
  | "instance_lapse_stopped"
  | "instance_lapse_deleted"
  | "instance_lapse_cleared"
  | "instance_lapse_sweep_failed"
  // Provider switches and operator controls
  // (docs/design/sandbox-provider-adapter.md §6, §9).
  | "migration_requested"
  | "migration_completed"
  | "migration_rolled_back"
  | "migration_failed"
  | "placement_orphan_destroyed"
  | "migration_acknowledged"
  | "migration_cancelled"
  | "placement_destroyed"
  | "placement_destroy_failed"
  | "admin_defaults_recomputed"
  | "admin_provider_drained"
  | "admin_provider_retired"
  | "admin_price_set"
  | "admin_cutover_reversed"
  | "admin_migration_forced"
  | "provider_retire_completed";

export type RemoteAuditSeverity = "info" | "warning" | "error";

export interface AuditEvent {
  /** Null only for operator actions that touch no one user's instance. */
  ownerUserId: string | null;
  instanceId?: string | null;
  endpointId?: string | null;
  eventType: RemoteAuditEventType;
  detail?: Record<string, unknown>;
  /** Threads the desktop request / Edge Function operation / provider call
   * together. See `_shared/remote/correlation.ts`. Optional only for call
   * sites (background reconciliation, admin actions with their own
   * identifier scheme) that do not have an inbound HTTP request. */
  correlationId?: string | null;
  providerRequestId?: string | null;
  idempotencyKey?: string | null;
  durationMs?: number | null;
  severity?: RemoteAuditSeverity;
}

export async function recordAuditEvent(supabase: SupabaseClient, params: AuditEvent): Promise<void> {
  // A `_failed` event is an error without the caller saying so; forgetting
  // would drop the row out of `remote_recent_failures`.
  const severity = params.severity ?? (params.eventType.endsWith("_failed") ? "error" : "info");
  const { error } = await supabase.from("remote_audit_events").insert({
    owner_user_id: params.ownerUserId,
    instance_id: params.instanceId ?? null,
    endpoint_id: params.endpointId ?? null,
    event_type: params.eventType,
    detail: params.detail ?? {},
    correlation_id: params.correlationId ?? null,
    provider_request_id: params.providerRequestId ?? null,
    idempotency_key: params.idempotencyKey ?? null,
    duration_ms: params.durationMs ?? null,
    severity,
  });
  // Audit recording failures must not silently vanish, but they also must
  // not fail the underlying lifecycle operation the caller already
  // committed to the provider — log and continue.
  if (error) {
    const correlationSuffix = params.correlationId ? ` correlation_id=${params.correlationId}` : "";
    console.error(`failed to record audit event ${params.eventType}${correlationSuffix}: ${error.message}`);
  }
}

export const CUTOFF_REASON_MAX = 200;

/**
 * The audit event for a cutoff the desktop reports (`report_cutoff`), or
 * null when it names an instance or endpoint the caller does not own: the
 * row is the caller's, so it must not point at anyone else's resources.
 */
export async function cutoffAuditEvent(
  body: Record<string, unknown>,
  ownerUserId: string,
  owns: { instance(id: string): Promise<boolean>; endpoint(id: string): Promise<boolean> },
): Promise<AuditEvent | null> {
  const instanceId = typeof body.instance_id === "string" ? body.instance_id : null;
  const endpointId = typeof body.endpoint_id === "string" ? body.endpoint_id : null;
  if (instanceId && !(await owns.instance(instanceId))) return null;
  if (endpointId && !(await owns.endpoint(endpointId))) return null;
  return {
    ownerUserId,
    instanceId,
    endpointId,
    eventType: "certificate_cutoff_forced",
    detail: { reason: String(body.reason).slice(0, CUTOFF_REASON_MAX) },
    severity: "warning",
  };
}

/** Binds the fields every event of one request shares. */
export function auditFor(
  supabase: SupabaseClient,
  base: Omit<AuditEvent, "eventType">,
): (eventType: RemoteAuditEventType, more?: Partial<AuditEvent>) => Promise<void> {
  return (eventType, more) => recordAuditEvent(supabase, { ...base, eventType, ...more });
}

/** Milliseconds since the call, for an event's `durationMs`. */
export function startTimer(): () => number {
  const start = Date.now();
  return () => Date.now() - start;
}
