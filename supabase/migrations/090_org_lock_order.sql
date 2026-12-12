-- B-10: these organization writes checked the actor's role before they
-- locked the organization row, so an owner or admin being removed or
-- demoted at the same moment could still finish one action. Each now locks
-- the organization first, as promote, demote, set_role and delete do. The
-- bodies are otherwise unchanged from 073, 069 and 028.

create or replace function public.organization_invite(p_actor uuid, p_org_id uuid, p_email text)
returns jsonb
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_token text := encode(extensions.gen_random_bytes(32), 'hex');
  v_invite public.organization_invites;
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_manager(p_org_id, p_actor);

  if char_length(v_email) > 320 or v_email !~ '^[^@[:space:]]+@[^@[:space:]]+\.[^@[:space:]]+$' then
    raise exception 'Enter a valid email address.'
      using errcode = 'PT400', hint = 'invalid_email';
  end if;

  if exists (
    select 1
    from public.organization_members m
    join auth.users u on u.id = m.user_id
    where m.org_id = p_org_id and lower(u.email) = v_email
  ) then
    raise exception 'That address already belongs to a member.'
      using errcode = 'PT409', hint = 'already_member';
  end if;

  update public.organization_invites v
  set token_hash = encode(sha256(convert_to(v_token, 'UTF8')), 'hex'),
      invited_by = p_actor,
      expires_at = now() + interval '24 hours'
  where v.org_id = p_org_id
    and v.email = v_email
    and v.accepted_at is null
    and v.revoked_at is null
    and v.expires_at > now()
  returning * into v_invite;

  if not found then
    insert into public.organization_invites (org_id, email, token_hash, invited_by, expires_at)
    values (
      p_org_id, v_email, encode(sha256(convert_to(v_token, 'UTF8')), 'hex'), p_actor,
      now() + interval '24 hours'
    )
    returning * into v_invite;
  end if;

  return jsonb_build_object(
    'invite_id', v_invite.id,
    'email', v_invite.email,
    'expires_at', v_invite.expires_at,
    'token', v_token
  );
end;
$$;

create or replace function public.organization_revoke_invite(p_actor uuid, p_invite_id uuid)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_org_id uuid;
begin
  select v.org_id into v_org_id from public.organization_invites v where v.id = p_invite_id;
  perform 1 from public.organizations o where o.id = v_org_id for update;
  if v_org_id is null
    or treq_internal.organization_role(v_org_id, p_actor) not in ('owner', 'admin')
    or treq_internal.organization_role(v_org_id, p_actor) is null then
    raise exception 'Invite not found.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  update public.organization_invites v
  set revoked_at = now()
  where v.id = p_invite_id
    and v.accepted_at is null
    and v.revoked_at is null;
  if not found then
    raise exception 'This invite was already accepted or revoked.'
      using errcode = 'PT409', hint = 'invite_not_pending';
  end if;
end;
$$;

create or replace function public.organization_remove_member(p_actor uuid, p_org_id uuid, p_user_id uuid)
returns void
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);
  perform treq_internal.organization_drop_member(p_org_id, p_user_id, p_actor);
end;
$$;

create or replace function public.organization_attach_installation(
  p_actor uuid,
  p_org_id uuid,
  p_installation_id bigint
)
returns text
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_installation public.github_app_installations;
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  select * into v_installation
  from public.github_app_installations i
  where i.id = p_installation_id
  for update;

  if v_installation.id is not null and v_installation.organization_id = p_org_id then
    return 'already_attached';
  end if;
  if v_installation.id is null or v_installation.linked_user_id is distinct from p_actor then
    raise exception 'Link this GitHub App installation to your account first.'
      using errcode = 'PT404', hint = 'installation_not_found';
  end if;
  if v_installation.organization_id is not null then
    raise exception 'This installation already belongs to another organization.'
      using errcode = 'PT409', hint = 'installation_in_other_organization';
  end if;

  update public.github_app_installations i
  set organization_id = p_org_id, updated_at = now()
  where i.id = p_installation_id;
  return 'attached';
end;
$$;

-- B-11: deleting an organization was refused only while its Team entitled
-- it (trialing, active, past_due). An incomplete, unpaid or paused Team
-- can still charge, so any Team subscription that has not ended blocks the
-- deletion, also when the last owner's account deletion would delete it.
create function treq_internal.organization_team_not_ended(p_org_id uuid)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select exists (
    select 1 from public.billing_subscriptions s
    where s.owner_type = 'organization' and s.owner_id = p_org_id and s.plan = 'team'
      and s.status not in ('canceled', 'incomplete_expired')
  );
$$;

revoke all on function treq_internal.organization_team_not_ended(uuid)
  from public, anon, authenticated, service_role;

create or replace function public.organization_delete(p_actor uuid, p_org_id uuid)
returns void
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  if treq_internal.organization_team_not_ended(p_org_id) then
    raise exception 'This organization has a Team subscription. Cancel it with Manage billing, then delete the organization once the subscription has ended.'
      using errcode = 'PT409', hint = 'team_subscription_active';
  end if;

  update public.github_app_installations i
  set organization_id = null, linked_user_id = p_actor, updated_at = now()
  where i.organization_id = p_org_id;

  delete from public.organization_invites v where v.org_id = p_org_id;
  delete from public.organization_members m where m.org_id = p_org_id;
  delete from public.organizations o where o.id = p_org_id;
end;
$$;

create or replace function treq_internal.organizations_on_account_delete()
returns trigger
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_org_id uuid;
  v_successor uuid;
begin
  for v_org_id in
    select m.org_id from public.organization_members m
    where m.user_id = old.id
    order by m.org_id
  loop
    perform 1 from public.organizations o where o.id = v_org_id for update;

    delete from public.organization_members m
    where m.org_id = v_org_id and m.user_id = old.id;

    select m.user_id into v_successor
    from public.organization_members m
    where m.org_id = v_org_id
    order by (m.role = 'owner') desc, m.created_at, m.user_id
    limit 1;

    if v_successor is null then
      -- Two co-owners deleting their accounts at once both pass
      -- delete-account's last-owner check; the second one lands here.
      if treq_internal.organization_team_not_ended(v_org_id) then
        raise exception 'You are the last owner of an organization with a Team subscription. Cancel it with Manage billing first.'
          using errcode = 'PT409', hint = 'team_subscription_active';
      end if;
      update public.github_app_installations i
      set organization_id = null, updated_at = now()
      where i.organization_id = v_org_id;
      delete from public.organization_invites v where v.org_id = v_org_id;
      delete from public.organizations o where o.id = v_org_id;
    else
      update public.organization_members m
      set role = 'owner'
      where m.org_id = v_org_id and m.user_id = v_successor and m.role <> 'owner';

      update public.github_app_installations i
      set linked_user_id = v_successor, updated_at = now()
      where i.organization_id = v_org_id
        and i.linked_user_id = old.id;
    end if;
  end loop;
  return old;
end;
$$;
