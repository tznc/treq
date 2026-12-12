// Who may call remote-admin, and as which operator.
//
// REMOTE_ADMIN_OPERATOR_KEYS is a JSON object of operator id -> hex SHA-256
// of that operator's key. The key a caller presents names the operator, so
// audit events carry an id the caller cannot choose, and one key can be
// removed without rotating everyone's. The scheduler needs its own entry:
// the hash of the key pg_cron reads from Vault (082_remote_maintenance_cron).
//
// Without that map, the single shared REMOTE_ADMIN_API_KEY still works
// (operatorId null: the caller's body names the operator, as before). It
// stops working once the map is set. A map that does not parse lets nobody
// in rather than falling back to the shared key.

export interface AdminCaller {
  /** null when the shared key was used and the operator is unknown. */
  operatorId: string | null;
}

const SHA256_HEX = /^[0-9a-f]{64}$/;

export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export async function authenticateAdmin(
  presentedKey: string,
  env: (name: string) => string | undefined,
): Promise<AdminCaller | null> {
  if (presentedKey.length === 0) return null;
  const map = env("REMOTE_ADMIN_OPERATOR_KEYS");
  if (map) {
    const entries = operatorKeys(map);
    if (!entries) return null;
    const presented = await sha256Hex(presentedKey);
    let operatorId: string | null = null;
    // Every entry is compared, so the time taken does not say which matched.
    for (const [id, hash] of entries) {
      if (timingSafeEqual(hash, presented)) operatorId = id;
    }
    return operatorId === null ? null : { operatorId };
  }
  const shared = env("REMOTE_ADMIN_API_KEY") ?? "";
  if (!shared || !timingSafeEqual(shared, presentedKey)) return null;
  console.warn("remote-admin: REMOTE_ADMIN_API_KEY is deprecated; set REMOTE_ADMIN_OPERATOR_KEYS");
  return { operatorId: null };
}

function operatorKeys(json: string): [string, string][] | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    // A map that is not JSON is a deploy mistake: nobody gets in.
    console.error("remote-admin: REMOTE_ADMIN_OPERATOR_KEYS is not valid JSON");
    return null;
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return null;
  const entries = Object.entries(parsed);
  const valid = entries.every(([id, hash]) => id.length > 0 && typeof hash === "string" && SHA256_HEX.test(hash));
  return valid && entries.length > 0 ? (entries as [string, string][]) : null;
}

// Constant time, so the check leaks nothing about how many leading
// characters matched.
export function timingSafeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}
