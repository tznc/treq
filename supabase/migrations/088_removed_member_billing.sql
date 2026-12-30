-- A-7: a removed member's workspace keeps its billing organization until
-- the lapse sweep stops it, so get_spend_status kept showing them the
-- organization's spend and caps. A non-member now gets their personal
-- status.
create or replace function public.get_spend_status()
returns jsonb
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
  v_user uuid := (select auth.uid());
  v_status jsonb;
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  v_status := treq_internal.cloud_spend_status(v_user, now());
  if v_status->>'scope' = 'organization'
     and treq_internal.organization_role((v_status->>'org_id')::uuid, v_user) is null then
    return treq_internal.spend_status(v_user, now()) || jsonb_build_object('scope', 'personal');
  end if;
  return v_status;
end;
$$;

-- A-8: accepting an invite cleared lapsed_at on every workspace of a user
-- who has Pro, and user_has_pro counts Team membership. A user with a
-- lapsed personal workspace could join any Team, or leave and rejoin, to
-- reset its 30-day deletion clock. Only the entitlement change below
-- (instance_cloud_entitled, as in clear_remote_lapse_on_entitlement) differs
-- from 030.
create or replace function public.organization_accept_invite(p_actor uuid, p_token text)
returns jsonb
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_hash text;
  v_org_id uuid;
  v_invite public.organization_invites;
  v_org public.organizations;
  v_result text;
begin
  if p_token is null or p_token !~ '^[0-9a-f]{64}$' then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;
  v_hash := encode(sha256(convert_to(p_token, 'UTF8')), 'hex');

  select v.org_id into v_org_id from public.organization_invites v where v.token_hash = v_hash;
  if v_org_id is null then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  -- Same lock order as organization_invite: the organization, then the invite.
  select * into v_org from public.organizations o where o.id = v_org_id for update;
  select * into v_invite from public.organization_invites v where v.token_hash = v_hash for update;
  if v_invite.id is null then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  if v_invite.accepted_at is not null then
    raise exception 'This invite has already been used.'
      using errcode = 'PT410', hint = 'invite_used';
  end if;
  if v_invite.revoked_at is not null then
    raise exception 'This invite was revoked. Ask an owner for a new link.'
      using errcode = 'PT410', hint = 'invite_revoked';
  end if;
  if v_invite.expires_at <= now() then
    raise exception 'This invite has expired. Ask an owner for a new link.'
      using errcode = 'PT410', hint = 'invite_expired';
  end if;

  if treq_internal.organization_role(v_org.id, p_actor) is not null then
    v_result := 'already_member';
  else
    insert into public.organization_members (org_id, user_id, role)
    values (v_org.id, p_actor, 'member');
    v_result := 'joined';
  end if;

  update public.organization_invites
  set accepted_at = now(), accepted_by = p_actor
  where id = v_invite.id;

  -- A workspace lapse recorded earlier no longer counts toward deletion
  -- once the workspace is entitled again: one billed to this organization.
  -- Team membership does not pay for a personal workspace (068).
  update public.remote_instances r
  set lapsed_at = null, updated_at = now()
  where r.owner_user_id = p_actor
    and r.lapsed_at is not null
    and r.status <> 'deleted'
    and treq_internal.instance_cloud_entitled(r.owner_user_id, r.billing_org_id);

  return jsonb_build_object('organization_id', v_org.id, 'name', v_org.name, 'result', v_result);
end;
$$;
