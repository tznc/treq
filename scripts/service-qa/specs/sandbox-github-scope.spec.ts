/**
 * Sandbox GitHub tokens (`integration-proxy` /github/token) against the
 * local database: the owner's cloud entitlement (has_cloud) and the
 * repositories registered for the sandbox's instance (`remote-instance`
 * register_repository, `remote_repositories`).
 *
 * Runs remote-instance/lib.ts and the proxy's handler in this process with
 * the service-role client. GitHub is a stub `fetch`; the provider is the
 * in-memory LocalProvider.
 */
import { randomUUID } from "node:crypto";
import { expect, it, jest } from "@jest/globals";
import { userHasCloud, userHasPro } from "../../../supabase/functions/_shared/billing/entitlement";
import { LocalProvider } from "../../../supabase/functions/_shared/remote/local-provider";
import { placementGithubRepositories } from "../../../supabase/functions/_shared/remote/repository-registration";
import { sandboxGithubTokens } from "../../../supabase/functions/integration-proxy/github-token";
import { handleRemoteInstanceAction } from "../../../supabase/functions/remote-instance/lib";
import { clearBilling, endPro, grantPro } from "../billing";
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

function githubStub() {
  return jest.fn<typeof globalThis.fetch>(async (input) =>
    String(input).includes("/access_tokens")
      ? new Response(JSON.stringify({ token: "ghs_x", expires_at: "2027-01-01T00:00:00Z" }), { status: 201 })
      : new Response(JSON.stringify({ permissions: { push: true } }))
  );
}

function tokens(userId: string, placementId: string, repositories: string[], fetch = githubStub()) {
  return sandboxGithubTokens(repositories, {
    fetch,
    appJwt: async () => "app-jwt",
    userToken: async () => "ghu_owner",
    installationFor: async () => 1,
    hasCloud: () => userHasCloud(admin, userId),
    registeredRepositories: () => placementGithubRepositories(admin, placementId, false),
  });
}

it("limits sandbox GitHub tokens to entitled owners and registered repositories", async () => {
  const owner = await createTestUser();
  const other = await createTestUser();
  try {
    const grant = await grantPro(admin, owner.user.id);
    const ensured = await call(owner.user.id, "ensure");
    expect(ensured.status).toBe(200);
    const instanceId = (ensured.json.instance as { instance_id: string }).instance_id;
    const { data: placement } = await admin
      .from("remote_instance_placements")
      .select("id")
      .eq("instance_id", instanceId)
      .eq("role", "active")
      .single();
    const placementId = (placement as { id: string }).id;

    // Nothing registered yet: any repository the owner can push to, as before.
    expect((await tokens(owner.user.id, placementId, ["acme/app"])).status).toBe(200);

    const register = { instance_id: instanceId, remote_path: "~/treq", remote_url: "https://github.com/tznc/treq.git" };
    expect((await call(other.user.id, "register_repository", register)).status).toBe(404);
    expect((await call(owner.user.id, "register_repository", register)).status).toBe(200);
    expect((await call(owner.user.id, "register_repository", register)).status).toBe(200);
    expect(await placementGithubRepositories(admin, placementId, false)).toEqual(new Set(["tznc/treq"]));

    const scoped = await tokens(owner.user.id, placementId, ["tznc/treq", "acme/app"]);
    expect(scoped).toMatchObject({
      status: 200,
      body: {
        tokens: [{ repositories: ["tznc/treq"] }],
        errors: [{ repository: "acme/app", code: "repository_not_registered" }],
      },
    });

    await endPro(admin, grant);
    const lapsed = await tokens(owner.user.id, placementId, ["tznc/treq"]);
    expect(lapsed).toMatchObject({ status: 402, body: { code: "pro_required" } });

    await recordOutcome("sandbox-github-scope-01", {
      expectations: [
        "register_repository saves the owner's repository (twice, idempotently) and answers 404 for another user.",
        "Once a repository is registered, /github/token mints only for it and refuses acme/app as repository_not_registered.",
        "Without cloud entitlement /github/token answers 402 pro_required.",
      ],
      details: { instanceId, placementId },
    });
  } finally {
    await clearBilling(admin, [owner.user.id]);
    await deleteTestUser(admin, owner.user.id);
    await deleteTestUser(admin, other.user.id);
  }
});
