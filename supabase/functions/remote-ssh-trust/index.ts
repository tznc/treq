// Edge function: SSH trust and authentication for Remote Development.
//
// POST body: { action, idempotency_key?, ...action-specific fields }
// action:
//   "register_client_key"    - register a user-selected SSH public key (public material only)
//   "revoke_client_key"      - independently revoke one key
//   "issue_certificate"      - sign a short-lived OpenSSH user certificate for a managed instance
//   "report_cutoff"          - record a client-side forced cutoff in the audit trail
//
// Every action only touches the database, so none requires Pro: a user
// whose Pro ended can still revoke keys.
//
// Auth: user JWT in Authorization header. Every action re-derives ownership
// from `owner_user_id` server-side; a caller-supplied instance_id/key_id is
// only ever used to look up a row already scoped to that owner (PRD
// "Security requirements": never trust client-supplied IDs alone).
//
// The SSH CA private key lives only in this function's environment
// (REMOTE_SSH_CA_ED25519_SEED_BASE64) - it is read to sign a certificate and
// never included in any response or database write.

import { createClient, type SupabaseClient } from "npm:@supabase/supabase-js@2.95.3";
import { recordAuditEvent, startTimer } from "../_shared/remote/audit.ts";
import { correlationIdFromRequest, logWithCorrelation } from "../_shared/remote/correlation.ts";
import {
  beginOperation,
  completeOperation,
  findExistingOperation,
  getInstanceById,
  type InstanceRow,
} from "../_shared/remote/instance-store.ts";
import {
  findClientKeyByFingerprint,
  getOwnedClientKey,
  insertClientKey,
  listClientKeys,
  revokeClientKey,
  type ClientKeyRow,
} from "../_shared/remote/client-key-store.ts";
import { extractEd25519RawKey, parseOpenSshPublicKey, UnsupportedKeyError } from "../_shared/remote/ssh-keys.ts";
import { caKeyMaterialFromEnv, issueEd25519UserCertificate, randomSerial } from "../_shared/remote/ssh-cert.ts";
import { ProviderError, providerClientMessage } from "../_shared/remote/provider.ts";
import { relayUrlForEndpoint } from "../_shared/remote/ssh-relay.ts";
import { must } from "../_shared/remote/db.ts";
import { corsHeaders, json } from "../_shared/http/json.ts";
import { errorMessage } from "../_shared/error-message.ts";


// Certificates are deliberately short-lived (PRD "Certificate lifetime
// should be short enough to bound loss exposure while allowing normal
// reconnects") while still tolerating a slow client clock or a long-running
// interactive session started just before expiry.
const CERTIFICATE_VALIDITY_MINUTES = 20;
const CERTIFICATE_CLOCK_SKEW_MINUTES = 2;

class ValidationError extends Error {
  constructor(message: string, public readonly status = 400) {
    super(message);
  }
}

function requireIdempotencyKey(body: Record<string, unknown>): string {
  const key = body.idempotency_key;
  if (typeof key !== "string" || key.length === 0) throw new ValidationError("idempotency_key is required");
  return key;
}

function requireString(body: Record<string, unknown>, field: string): string {
  const value = body[field];
  if (typeof value !== "string" || value.length === 0) throw new ValidationError(`${field} is required`);
  return value;
}

Deno.serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { headers: corsHeaders, status: 204 });
  if (req.method !== "POST") return json({ error: "Method not allowed" }, 405);

  const authHeader = req.headers.get("authorization") ?? "";
  const userToken = authHeader.replace(/^Bearer\s+/i, "");
  if (!userToken) return json({ error: "Unauthorized" }, 401);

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
  if (authError || !user) return json({ error: "Unauthorized" }, 401);

  let body: Record<string, unknown>;
  try {
    body = await req.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }

  const action = body.action;
  const supabase = createClient(supabaseUrl, supabaseServiceKey);
  const correlationId = correlationIdFromRequest(req);

  try {
    switch (action) {
      case "register_client_key":
        return await handleRegisterClientKey(supabase, user.id, body, correlationId);
      case "revoke_client_key":
        return await handleRevokeClientKey(supabase, user.id, body, correlationId);
      case "issue_certificate":
        return await handleIssueCertificate(supabase, user.id, body, correlationId);
      case "report_cutoff":
        return await handleReportCutoff(supabase, user.id, body, correlationId);
      default:
        return json({ error: `Unknown action '${action}'` }, 400, correlationId);
    }
  } catch (err) {
    if (err instanceof ValidationError) return json({ error: err.message }, err.status, correlationId);
    if (err instanceof UnsupportedKeyError) return json({ error: err.message }, 400, correlationId);
    if (err instanceof ProviderError) {
      logWithCorrelation(correlationId, "error", `remote-ssh-trust action=${action} provider ${err.kind}: ${err.message}`);
      return json({ error: providerClientMessage(err), provider_error: err.kind }, 502, correlationId);
    }
    logWithCorrelation(correlationId, "error", `remote-ssh-trust action=${action} failed: ${errorMessage(err)}`);
    return json({ error: "Internal error" }, 500, correlationId);
  }
});

function toClientKeyResponse(row: ClientKeyRow) {
  return {
    id: row.id,
    algorithm: row.algorithm,
    fingerprint_sha256: row.fingerprint_sha256,
    comment: row.comment,
    created_at: row.created_at,
    revoked_at: row.revoked_at,
  };
}

// Register a user-selected public key. Only public material, its algorithm,
// and its fingerprint are stored (PRD "Client key policy") - the request
// body never carries a private key and none is generated here.
async function handleRegisterClientKey(
  supabase: SupabaseClient,
  ownerUserId: string,
  body: Record<string, unknown>,
  correlationId: string,
): Promise<Response> {
  const idempotencyKey = requireIdempotencyKey(body);
  const publicKeyLine = requireString(body, "public_key");
  const comment: string | null = typeof body.comment === "string" ? body.comment : null;

  const existingOp = await findExistingOperation(supabase, ownerUserId, idempotencyKey);
  if (existingOp) {
    const keys = await listClientKeys(supabase, ownerUserId);
    return json({ operation_id: existingOp.id, status: existingOp.status, keys: keys.map(toClientKeyResponse) }, 200, correlationId);
  }

  const parsed = await parseOpenSshPublicKey(publicKeyLine);

  const op = await beginOperation(supabase, {
    ownerUserId,
    instanceId: null,
    operationType: "register_client_key",
    idempotencyKey,
  });

  const existing = await findClientKeyByFingerprint(supabase, ownerUserId, parsed.fingerprintSha256);
  if (existing && !existing.revoked_at) {
    await completeOperation(supabase, op.id, { status: "succeeded" });
    return json({ operation_id: op.id, status: "succeeded", key: toClientKeyResponse(existing) }, 200, correlationId);
  }

  const row = await insertClientKey(supabase, {
    ownerUserId,
    publicKey: publicKeyLine,
    algorithm: parsed.algorithm,
    fingerprintSha256: parsed.fingerprintSha256,
    comment: comment ?? parsed.comment,
  });
  await completeOperation(supabase, op.id, { status: "succeeded" });
  await recordAuditEvent(supabase, {
    ownerUserId,
    eventType: "client_key_registered",
    detail: { key_id: row.id, algorithm: row.algorithm, fingerprint: row.fingerprint_sha256 },
    correlationId,
    idempotencyKey,
  });
  return json({ operation_id: op.id, status: "succeeded", key: toClientKeyResponse(row) }, 200, correlationId);
}

// Each client key is independently revocable (PRD Goal 6/7).
async function handleRevokeClientKey(
  supabase: SupabaseClient,
  ownerUserId: string,
  body: Record<string, unknown>,
  correlationId: string,
): Promise<Response> {
  const idempotencyKey = requireIdempotencyKey(body);
  const keyId = requireString(body, "key_id");

  const existingOp = await findExistingOperation(supabase, ownerUserId, idempotencyKey);
  if (existingOp) return json({ operation_id: existingOp.id, status: existingOp.status }, 200, correlationId);

  const key = await getOwnedClientKey(supabase, ownerUserId, keyId);
  if (!key) throw new ValidationError("Key does not belong to this user", 404);

  const op = await beginOperation(supabase, {
    ownerUserId,
    instanceId: null,
    operationType: "revoke_client_key",
    idempotencyKey,
  });
  await revokeClientKey(supabase, ownerUserId, keyId);
  await completeOperation(supabase, op.id, { status: "succeeded" });
  await recordAuditEvent(supabase, {
    ownerUserId,
    eventType: "client_key_revoked",
    detail: { key_id: keyId, fingerprint: key.fingerprint_sha256 },
    correlationId,
    idempotencyKey,
  });
  return json({ operation_id: op.id, status: "succeeded" }, 200, correlationId);
}

// Resolves and verifies an owned, ready managed instance with its endpoint,
// per the "verifies ownership, key status, and instance status" step of the
// PRD's certificate flow.
async function requireReadyOwnedInstance(
  supabase: SupabaseClient,
  ownerUserId: string,
  instanceId: string,
): Promise<InstanceRow> {
  const instance = await getInstanceById(supabase, ownerUserId, instanceId);
  if (!instance) throw new ValidationError("Instance does not belong to this user", 404);
  if (instance.status !== "ready") {
    throw new ValidationError(`Instance is not ready (status: ${instance.status})`, 409);
  }
  if (!instance.endpoint_id) throw new ValidationError("Instance has no endpoint recorded yet", 409);
  return instance;
}

async function requireActiveOwnedKey(
  supabase: SupabaseClient,
  ownerUserId: string,
  keyId: string,
): Promise<ClientKeyRow> {
  const key = await getOwnedClientKey(supabase, ownerUserId, keyId);
  if (!key) throw new ValidationError("Key does not belong to this user", 404);
  if (key.revoked_at) throw new ValidationError("Key has been revoked", 409);
  return key;
}

// Signs a short-lived OpenSSH user certificate for a managed instance (PRD
// "Managed VM certificate flow", steps 4-5). The CA private key is read from
// an Edge Function secret for the duration of this call only.
async function handleIssueCertificate(
  supabase: SupabaseClient,
  ownerUserId: string,
  body: Record<string, unknown>,
  correlationId: string,
): Promise<Response> {
  const elapsed = startTimer();
  const instanceId = requireString(body, "instance_id");
  const keyId = requireString(body, "key_id");
  // The desktop client's silent-renewal loop (PRD "Silent renewal while the
  // session is active") calls this same action again ahead of expiry rather
  // than a separate endpoint - it sets `renewal: true` purely so the audit
  // trail records a renewal distinctly from first issuance ("certificate
  // serial, principals, issue time, and expiry... each renewal").
  const isRenewal = body.renewal === true;

  const instance = await requireReadyOwnedInstance(supabase, ownerUserId, instanceId);
  const key = await requireActiveOwnedKey(supabase, ownerUserId, keyId);

  if (key.algorithm !== "ssh-ed25519") {
    // Real gap, not a stub: only ed25519 user keys are certified today (see
    // ssh-cert.ts doc comment). RSA/ECDSA certificate signing is future work.
    throw new ValidationError(
      `Certificate signing is only implemented for ssh-ed25519 keys (this key is ${key.algorithm})`,
      400,
    );
  }

  const endpointRow = must(await supabase
    .from("remote_endpoints")
    .select("id, hostname, port, username, source, instance_id")
    .eq("id", instance.endpoint_id)
    .eq("owner_user_id", ownerUserId)
    .maybeSingle(), "read endpoint");
  if (!endpointRow) throw new ValidationError("Endpoint does not belong to this user", 404);

  const hostKeyRows = must(await supabase
    .from("remote_endpoint_host_keys")
    .select("algorithm, fingerprint_sha256, comment")
    .eq("endpoint_id", endpointRow.id)
    // The service role bypasses RLS, so filter on owner here too. A host
    // key owned by anyone else must never be served as trusted for this
    // user's endpoint, even if such a row were written by mistake.
    .eq("owner_user_id", ownerUserId)
    .is("revoked_at", null)
    .order("generation", { ascending: false }), "read host keys");

  const parsedUserKey = await parseOpenSshPublicKey(key.public_key);
  const rawUserKey = extractEd25519RawKey(parsedUserKey);

  const ca = caKeyMaterialFromEnv();
  const now = new Date();
  const validAfter = new Date(now.getTime() - CERTIFICATE_CLOCK_SKEW_MINUTES * 60_000);
  const validBefore = new Date(now.getTime() + CERTIFICATE_VALIDITY_MINUTES * 60_000);
  const serial = randomSerial();

  let issued: Awaited<ReturnType<typeof issueEd25519UserCertificate>>;
  try {
    issued = await issueEd25519UserCertificate({
      ca,
      userPublicKey: rawUserKey,
      principals: [endpointRow.username, instance.id],
      serial,
      keyId: `treq:${ownerUserId}:${instance.id}`,
      validAfter,
      validBefore,
    });
  } catch (err) {
    await recordAuditEvent(supabase, {
      ownerUserId,
      instanceId: instance.id,
      endpointId: endpointRow.id,
      eventType: isRenewal ? "certificate_renewal_failed" : "certificate_issue_failed",
      detail: { error: errorMessage(err) },
      correlationId,
      durationMs: elapsed(),
    });
    throw err;
  }

  await recordAuditEvent(supabase, {
    ownerUserId,
    instanceId: instance.id,
    endpointId: endpointRow.id,
    eventType: isRenewal ? "certificate_renewed" : "certificate_issued",
    detail: {
      serial: issued.serial,
      principals: [endpointRow.username, instance.id],
      issued_at: validAfter.toISOString(),
      expires_at: validBefore.toISOString(),
      key_id: key.id,
    },
    correlationId,
    durationMs: elapsed(),
  });

  return json({
    certificate: issued.certificateLine,
    serial: issued.serial,
    expires_at: validBefore.toISOString(),
    endpoint: {
      id: endpointRow.id,
      instance_id: endpointRow.instance_id,
      source: { type: "managed", provider: instance.provider_kind, generation: instance.generation },
      hostname: endpointRow.hostname,
      port: endpointRow.port,
      username: endpointRow.username,
      host_keys: (hostKeyRows ?? []).map((row: { algorithm: string; fingerprint_sha256: string; comment: string | null }) => ({
        algorithm: row.algorithm,
        fingerprint_sha256: row.fingerprint_sha256,
        comment: row.comment,
      })),
      authentication: { type: "certificate", key_reference: key.id },
      // Managed machines expose no raw TCP ingress, so endpoints are reached
      // through the `remote-ssh-relay` Edge Function. `hostname`/`port`
      // above name sshd as seen from inside the machine, not a dialable
      // address. The URL carries only ids; the client sends its session JWT
      // in a header on each connection.
      transport: { type: "relay", url: relayUrlForEndpoint(endpointRow.id, key.id) },
    },
  }, 200, correlationId);
}

// Records that the desktop client forced a hard cutoff for an endpoint (PRD
// "Hard cutoff on revocation or expiry"). The cutoff itself already
// happened client-side (open channels torn down, further commands refused)
// before this call is made - this is purely so "forced cutoffs from key
// revocation or certificate lapse" are correlatable in the same audit trail
// as the revocation or lapse that caused them. Best-effort: the client does
// not block its own cutoff on this call succeeding, so failures here are
// swallowed by the caller rather than surfaced to the user.
async function handleReportCutoff(
  supabase: SupabaseClient,
  ownerUserId: string,
  body: Record<string, unknown>,
  correlationId: string,
): Promise<Response> {
  const reason = requireString(body, "reason");
  const instanceId = typeof body.instance_id === "string" ? body.instance_id : null;
  const endpointId = typeof body.endpoint_id === "string" ? body.endpoint_id : null;

  await recordAuditEvent(supabase, {
    ownerUserId,
    instanceId,
    endpointId,
    eventType: "certificate_cutoff_forced",
    detail: { reason },
    correlationId,
    severity: "warning",
  });
  return json({ status: "recorded" }, 200, correlationId);
}
