// register_repository: the owner's app records a GitHub repository it
// cloned or opened on their cloud workspace, as a `remote_repositories` row
// on the instance's managed endpoint. Once an instance has any,
// integration-proxy mints sandbox GitHub tokens only for these, so a
// sandbox's integration secret cannot reach the owner's other repositories.
// The sandbox itself cannot register: this takes the user's JWT.

import type { SupabaseClient } from "npm:@supabase/supabase-js@2.95.3";
import { must } from "./db.ts";
import { listInstanceRepositories } from "./placement-store.ts";

const GITHUB_URL = /^https:\/\/github\.com\/([A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+?)(?:\.git)?\/?$/;

/** Lowercase `owner/name` of an `https://github.com/owner/name[.git]` URL, else null. */
export function githubRepository(url: string): string | null {
  const name = GITHUB_URL.exec(url)?.[1]?.toLowerCase();
  return name && !name.split("/").some((part) => /^\.+$/.test(part)) ? name : null;
}

export interface RepositoryRegistration {
  endpointId: string;
  remotePath: string;
  remoteUrl: string;
  displayName: string;
}

export interface RegisterRepositoryDeps {
  /** The caller's live instance, or null. */
  instance(): Promise<{ id: string; endpoint_id: string | null } | null>;
  save(registration: RepositoryRegistration): Promise<void>;
}

const MAX_PATH = 1024;

const invalid = (error: string) => ({ status: 400, body: { error, code: "validation_error" } });

export async function handleRegisterRepository(
  body: Record<string, unknown>,
  deps: RegisterRepositoryDeps,
): Promise<{ status: number; body: unknown }> {
  const { instance_id: instanceId, remote_path: path, remote_url: url } = body;
  if (typeof path !== "string" || !path || path.length > MAX_PATH || path.startsWith("-") ||
      [...path].some((ch) => ch.charCodeAt(0) < 0x20 || ch.charCodeAt(0) === 0x7f)) {
    return invalid("remote_path must be a path on the machine");
  }
  const name = typeof url === "string" ? githubRepository(url) : null;
  if (!name) return invalid("remote_url must be https://github.com/<owner>/<name>");
  const instance = await deps.instance();
  if (!instance || instance.id !== instanceId || !instance.endpoint_id) {
    return { status: 404, body: { error: "Instance not found", code: "not_found" } };
  }
  await deps.save({
    endpointId: instance.endpoint_id,
    remotePath: path,
    remoteUrl: `https://github.com/${name}.git`,
    displayName: name,
  });
  return { status: 200, body: { repository: name, remote_path: path } };
}

/** Saves a registration as the service role; one row per endpoint and path. */
export function supabaseRepositoryStore(supabase: SupabaseClient, ownerUserId: string) {
  return async (r: RepositoryRegistration): Promise<void> => {
    const fields = { remote_url: r.remoteUrl, display_name: r.displayName, updated_at: new Date().toISOString() };
    const updated = must(
      await supabase.from("remote_repositories").update(fields)
        .eq("endpoint_id", r.endpointId).eq("remote_path", r.remotePath).select("id"),
      "update repository",
    ) as unknown[] | null;
    if (updated?.length) return;
    must(
      await supabase.from("remote_repositories").insert({
        ...fields,
        owner_user_id: ownerUserId,
        endpoint_id: r.endpointId,
        remote_path: r.remotePath,
      }),
      "register repository",
    );
  };
}

/**
 * The GitHub repositories registered for a placement's instance. Null while
 * it has none and `required` is false, so sandboxes of app versions that do
 * not register keep working.
 */
export async function placementGithubRepositories(
  supabase: SupabaseClient,
  placementId: string,
  required: boolean,
): Promise<Set<string> | null> {
  const placement = must(
    await supabase.from("remote_instance_placements").select("instance_id").eq("id", placementId).single(),
    "read placement",
  ) as { instance_id: string };
  const names = new Set<string>();
  for (const repo of await listInstanceRepositories(supabase, placement.instance_id)) {
    const name = repo.remote_url ? githubRepository(repo.remote_url) : null;
    if (name) names.add(name);
  }
  return names.size > 0 || required ? names : null;
}
