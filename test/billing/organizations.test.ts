import { describe, expect, it, vi } from "vitest";
import {
  handleOrganizationsRequest,
  inviteAcceptUrl,
  type OrganizationsDeps,
  type RpcResult,
} from "../../supabase/functions/organizations/lib.ts";

const USER_ID = "6f1c1f4e-6a8f-4a39-9d55-2b1f0b3f9a10";
const ORG_ID = "0b8d3f0e-2c1a-4f5e-9d7b-6a4c3e2f1a00";
const OTHER_ID = "11111111-2222-4333-8444-555555555555";
const TOKEN = "a".repeat(64);

type RpcCall = { fn: string; args: Record<string, unknown> };

// The checks on profiles.can_own_team (083_team_owner_flag.sql), answered
// apart from the action's own call; both pass unless a test says otherwise.
const CHECKS = ["account_can_own_team", "organization_team_enabled"];

function deps(
  result: RpcResult = { data: null, error: null },
  answers: Partial<Record<string, boolean>> = {},
) {
  const calls: RpcCall[] = [];
  const checks: RpcCall[] = [];
  const rpc = vi.fn(async (fn: string, args: Record<string, unknown>) => {
    if (CHECKS.includes(fn)) {
      checks.push({ fn, args });
      return { data: answers[fn] ?? true, error: null };
    }
    calls.push({ fn, args });
    return result;
  });
  return {
    calls,
    checks,
    deps: {
      userId: USER_ID,
      rpc,
      webUrl: "https://treq.dev/",
      invitesEnabled: true,
    } satisfies OrganizationsDeps,
  };
}

describe("inviteAcceptUrl", () => {
  it("points at the Team tab with the token in the fragment, not the query", () => {
    const url = new URL(inviteAcceptUrl("https://treq.dev/", TOKEN));
    expect(url.href).toBe(
      `https://treq.dev/dashboard?tab=team#invite=${TOKEN}`,
    );
    expect(url.search).toBe("?tab=team");
  });
});

describe("teams for flagged accounts (profiles.can_own_team)", () => {
  it("refuses create for an account that cannot own a team", async () => {
    const { calls, checks, deps: d } = deps(undefined, { account_can_own_team: false });
    const result = await handleOrganizationsRequest({ action: "create", name: "Acme" }, d);
    expect(result.status).toBe(403);
    expect(result.body).toMatchObject({ code: "team_not_enabled" });
    expect(checks).toEqual([{ fn: "account_can_own_team", args: { p_user_id: USER_ID } }]);
    expect(calls).toEqual([]);
  });

  it.each([
    [
      { action: "invite", organization_id: ORG_ID, email: "a@b.co" },
      { p_org_id: ORG_ID, p_invite_id: null, p_token: null },
      "organization_invite",
    ],
    [
      { action: "accept", token: TOKEN },
      { p_org_id: null, p_invite_id: null, p_token: TOKEN },
      "organization_accept_invite",
    ],
    [
      { action: "revoke_invite", invite_id: OTHER_ID },
      { p_org_id: null, p_invite_id: OTHER_ID, p_token: null },
      "organization_revoke_invite",
    ],
  ])("serves %o while invites are off when the team has a flagged owner", async (body, args, fn) => {
    const { calls, checks, deps: d } = deps({
      data: { invite_id: OTHER_ID, email: "a@b.co", expires_at: "x", token: TOKEN, org_id: ORG_ID },
      error: null,
    });
    const result = await handleOrganizationsRequest(body, { ...d, invitesEnabled: false });
    expect(result.status).toBe(200);
    expect(checks).toEqual([{ fn: "organization_team_enabled", args }]);
    expect(calls.map((c) => c.fn)).toEqual([fn]);
  });

  it("does not check the team while invites are on for every team", async () => {
    const { checks, deps: d } = deps({ data: null, error: null });
    await handleOrganizationsRequest({ action: "revoke_invite", invite_id: OTHER_ID }, d);
    expect(checks).toEqual([]);
  });
});

describe("handleOrganizationsRequest", () => {
  it.each([
    [{ action: "invite", organization_id: ORG_ID, email: "a@b.co" }],
    [{ action: "accept", token: TOKEN }],
    [{ action: "revoke_invite", invite_id: ORG_ID }],
  ])("refuses %o while invites are off for a team without a flagged owner", async (body) => {
    const { calls, deps: d } = deps(undefined, { organization_team_enabled: false });
    const result = await handleOrganizationsRequest(body, {
      ...d,
      invitesEnabled: false,
    });
    expect(result.status).toBe(404);
    expect(calls).toEqual([]);
  });

  it("still serves non-invite actions while invites are off", async () => {
    const { calls, deps: d } = deps({ data: { id: ORG_ID }, error: null });
    const result = await handleOrganizationsRequest(
      { action: "create", name: "Acme" },
      { ...d, invitesEnabled: false },
    );
    expect(result.status).toBe(200);
    expect(calls.map((c) => c.fn)).toEqual(["organization_create"]);
  });

  it("rejects an unknown action before calling Postgres", async () => {
    const { calls, deps: d } = deps();
    const result = await handleOrganizationsRequest({ action: "transfer" }, d);
    expect(result.status).toBe(400);
    expect(calls).toEqual([]);
  });

  it.each([
    [{ action: "create" }],
    [{ action: "invite", organization_id: ORG_ID }],
    [{ action: "invite", organization_id: "acme", email: "a@b.co" }],
    [{ action: "accept" }],
    [{ action: "revoke_invite", invite_id: 7 }],
    [{ action: "remove_member", organization_id: ORG_ID }],
    [{ action: "leave" }],
    [{ action: "promote_member", organization_id: ORG_ID }],
    [{ action: "promote_member", organization_id: ORG_ID, user_id: "mia" }],
    [{ action: "demote_owner", user_id: OTHER_ID }],
    [{ action: "set_role", organization_id: ORG_ID, user_id: OTHER_ID }],
    [
      {
        action: "set_role",
        organization_id: ORG_ID,
        user_id: OTHER_ID,
        role: "owner",
      },
    ],
    [{ action: "delete_organization" }],
    [{ action: "delete_organization", organization_id: "acme" }],
    [
      {
        action: "attach_installation",
        organization_id: ORG_ID,
        installation_id: -1,
      },
    ],
    [
      {
        action: "attach_installation",
        organization_id: ORG_ID,
        installation_id: "12",
      },
    ],
  ])("rejects missing or malformed fields: %j", async (body) => {
    const { calls, deps: d } = deps();
    const result = await handleOrganizationsRequest(body, d);
    expect(result.status).toBe(400);
    expect(calls).toEqual([]);
  });

  it("creates an organization owned by the caller", async () => {
    const { calls, deps: d } = deps({
      data: { id: ORG_ID, name: "Acme" },
      error: null,
    });
    const result = await handleOrganizationsRequest(
      { action: "create", name: "Acme" },
      d,
    );
    expect(calls).toEqual([
      { fn: "organization_create", args: { p_actor: USER_ID, p_name: "Acme" } },
    ]);
    expect(result).toEqual({
      status: 200,
      body: { organization: { id: ORG_ID, name: "Acme" } },
    });
  });

  it("returns an invite's accept URL and never the bare token", async () => {
    const { calls, deps: d } = deps({
      data: {
        invite_id: OTHER_ID,
        email: "mia@example.com",
        expires_at: "2026-10-12T00:00:00Z",
        token: TOKEN,
      },
      error: null,
    });
    const result = await handleOrganizationsRequest(
      { action: "invite", organization_id: ORG_ID, email: "Mia@Example.com" },
      d,
    );
    expect(calls).toEqual([
      {
        fn: "organization_invite",
        args: {
          p_actor: USER_ID,
          p_org_id: ORG_ID,
          p_email: "Mia@Example.com",
        },
      },
    ]);
    expect(result).toEqual({
      status: 200,
      body: {
        invite: {
          id: OTHER_ID,
          email: "mia@example.com",
          expires_at: "2026-10-12T00:00:00Z",
        },
        accept_url: `https://treq.dev/dashboard?tab=team#invite=${TOKEN}`,
      },
    });
  });

  it("accepts an invite by token for the caller", async () => {
    const { calls, deps: d } = deps({
      data: { organization_id: ORG_ID, name: "Acme", result: "joined" },
      error: null,
    });
    const result = await handleOrganizationsRequest(
      { action: "accept", token: TOKEN },
      d,
    );
    expect(calls).toEqual([
      {
        fn: "organization_accept_invite",
        args: { p_actor: USER_ID, p_token: TOKEN },
      },
    ]);
    expect(result).toEqual({
      status: 200,
      body: { organization: { id: ORG_ID, name: "Acme" }, result: "joined" },
    });
  });

  it.each([
    [
      { action: "revoke_invite", invite_id: OTHER_ID },
      "organization_revoke_invite",
      { p_actor: USER_ID, p_invite_id: OTHER_ID },
    ],
    [
      { action: "remove_member", organization_id: ORG_ID, user_id: OTHER_ID },
      "organization_remove_member",
      { p_actor: USER_ID, p_org_id: ORG_ID, p_user_id: OTHER_ID },
    ],
    [
      { action: "leave", organization_id: ORG_ID },
      "organization_leave",
      { p_actor: USER_ID, p_org_id: ORG_ID },
    ],
  ])("%j calls %s as the caller", async (body, fn, args) => {
    const { calls, deps: d } = deps();
    const result = await handleOrganizationsRequest(body, d);
    expect(calls).toEqual([{ fn, args }]);
    expect(result).toEqual({ status: 200, body: { ok: true } });
  });

  it.each([
    [
      { action: "promote_member", organization_id: ORG_ID, user_id: OTHER_ID },
      "organization_promote_member",
      "promoted",
    ],
    [
      { action: "demote_owner", organization_id: ORG_ID, user_id: OTHER_ID },
      "organization_demote_owner",
      "demoted",
    ],
  ])("%j calls %s as the caller", async (body, fn, outcome) => {
    const { calls, deps: d } = deps({ data: outcome, error: null });
    const result = await handleOrganizationsRequest(body, d);
    expect(calls).toEqual([
      { fn, args: { p_actor: USER_ID, p_org_id: ORG_ID, p_user_id: OTHER_ID } },
    ]);
    expect(result).toEqual({
      status: 200,
      body: { ok: true, result: outcome },
    });
  });

  it.each([
    "admin",
    "member",
  ])("sets a member's role to %s as the caller", async (role) => {
    const { calls, deps: d } = deps({ data: "updated", error: null });
    const result = await handleOrganizationsRequest(
      {
        action: "set_role",
        organization_id: ORG_ID,
        user_id: OTHER_ID,
        role,
      },
      d,
    );
    expect(calls).toEqual([
      {
        fn: "organization_set_role",
        args: {
          p_actor: USER_ID,
          p_org_id: ORG_ID,
          p_user_id: OTHER_ID,
          p_role: role,
        },
      },
    ]);
    expect(result).toEqual({
      status: 200,
      body: { ok: true, result: "updated" },
    });
  });

  it("deletes an organization as the caller", async () => {
    const { calls, deps: d } = deps();
    const result = await handleOrganizationsRequest(
      { action: "delete_organization", organization_id: ORG_ID },
      d,
    );
    expect(calls).toEqual([
      {
        fn: "organization_delete",
        args: { p_actor: USER_ID, p_org_id: ORG_ID },
      },
    ]);
    expect(result).toEqual({ status: 200, body: { ok: true } });
  });

  it("passes on the refusal to delete an organization that has Team", async () => {
    const message =
      "This organization has a Team subscription. Cancel it with Manage billing, then delete the organization once the subscription has ended.";
    const { deps: d } = deps({
      data: null,
      error: { message, code: "PT409", hint: "team_subscription_active" },
    });
    const result = await handleOrganizationsRequest(
      { action: "delete_organization", organization_id: ORG_ID },
      d,
    );
    expect(result).toEqual({
      status: 409,
      body: { error: message, code: "team_subscription_active" },
    });
  });

  it("attaches an installation", async () => {
    const { calls, deps: d } = deps({ data: "attached", error: null });
    const result = await handleOrganizationsRequest(
      {
        action: "attach_installation",
        organization_id: ORG_ID,
        installation_id: 4242,
      },
      d,
    );
    expect(calls).toEqual([
      {
        fn: "organization_attach_installation",
        args: { p_actor: USER_ID, p_org_id: ORG_ID, p_installation_id: 4242 },
      },
    ]);
    expect(result).toEqual({
      status: 200,
      body: { ok: true, result: "attached" },
    });
  });

  it.each([
    ["PT400", 400],
    ["PT403", 403],
    ["PT404", 404],
    ["PT409", 409],
    ["PT410", 410],
  ])("answers a %s refusal with HTTP %i and its code", async (code, status) => {
    const { deps: d } = deps({
      data: null,
      error: {
        message: "That address already belongs to a member.",
        code,
        hint: "already_member",
      },
    });
    const result = await handleOrganizationsRequest(
      { action: "invite", organization_id: ORG_ID, email: "x@example.com" },
      d,
    );
    expect(result).toEqual({
      status,
      body: {
        error: "That address already belongs to a member.",
        code: "already_member",
      },
    });
  });

  it("hides any other database error behind a 500", async () => {
    const { deps: d } = deps({
      data: null,
      error: { message: "relation does not exist", code: "42P01", hint: null },
    });
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    const result = await handleOrganizationsRequest(
      { action: "leave", organization_id: ORG_ID },
      d,
    );
    expect(result).toEqual({
      status: 500,
      body: { error: "Organization request failed" },
    });
    log.mockRestore();
  });
});
