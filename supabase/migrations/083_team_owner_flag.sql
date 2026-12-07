-- Who may own a team. Teams are not open to everyone yet: an admin turns
-- profiles.can_own_team on for an account, for example
--   update public.profiles set can_own_team = true where email = '...';
-- The organizations Edge Function refuses `create` for any other account,
-- and serves invites for a team only when one of its owners has the flag
-- (or TEAM_INVITES_ENABLED is set for every team).

alter table public.profiles
  add column can_own_team boolean not null default false;

-- "Users can update own profile" would let a user turn the flag on, so
-- users keep update on the other columns only.
revoke update on public.profiles from anon, authenticated;
grant update (email, full_name, avatar_url, updated_at) on public.profiles to authenticated;

create function public.account_can_own_team(p_user_id uuid)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select coalesce(
    (select p.can_own_team from public.profiles p where p.id = p_user_id),
    false);
$$;

-- Whether a team has an owner who may own a team. The team is named by its
-- id, by one of its invites' ids, or by an invite token (hashed the way
-- organization_invite stores it).
create function public.organization_team_enabled(
  p_org_id uuid, p_invite_id uuid, p_token text)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select exists (
    select 1
    from public.organization_members m
    join public.profiles p on p.id = m.user_id
    where m.role = 'owner'
      and p.can_own_team
      and m.org_id = coalesce(
        p_org_id,
        (select v.org_id from public.organization_invites v where v.id = p_invite_id),
        (select v.org_id from public.organization_invites v
          where v.token_hash = encode(sha256(convert_to(p_token, 'UTF8')), 'hex'))));
$$;

revoke all on function public.account_can_own_team(uuid) from public, anon, authenticated;
revoke all on function public.organization_team_enabled(uuid, uuid, text)
  from public, anon, authenticated;
grant execute on function public.account_can_own_team(uuid) to service_role;
grant execute on function public.organization_team_enabled(uuid, uuid, text) to service_role;
