-- profiles.can_own_team from 083_team_owner_flag.sql: only an admin sets it,
-- account_can_own_team reads it, and organization_team_enabled says whether
-- a team has an owner with it, by organization, invite id or invite token.
begin;
select plan(16);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000001a1', 'flag-owner@example.com'),
  ('00000000-0000-0000-0000-0000000001a2', 'flag-plain@example.com');

select has_column('public', 'profiles', 'can_own_team', 'profiles has can_own_team');
select col_default_is('public', 'profiles', 'can_own_team', 'false', 'can_own_team defaults to false');
select col_not_null('public', 'profiles', 'can_own_team', 'can_own_team is never null');

-- ── Users cannot turn it on ────────────────────────────────────────────────
set local role authenticated;
select set_config('request.jwt.claims',
  '{"sub":"00000000-0000-0000-0000-0000000001a2","role":"authenticated"}', true);
select throws_ok(
  $$update public.profiles set can_own_team = true where id = '00000000-0000-0000-0000-0000000001a2'$$,
  '42501', null, 'a user cannot set can_own_team on their own profile');
select lives_ok(
  $$update public.profiles set full_name = 'Plain' where id = '00000000-0000-0000-0000-0000000001a2'$$,
  'a user can still update their name');
select is(
  (select can_own_team from public.profiles where id = '00000000-0000-0000-0000-0000000001a2'),
  false, 'a user can read their own can_own_team');
reset role;

-- An admin (here the test's superuser) turns it on.
update public.profiles set can_own_team = true where id = '00000000-0000-0000-0000-0000000001a1';

set local role service_role;
select set_config('request.jwt.claims', '{"role":"service_role"}', true);
select is(public.account_can_own_team('00000000-0000-0000-0000-0000000001a1'), true,
  'a flagged account can own a team');
select is(public.account_can_own_team('00000000-0000-0000-0000-0000000001a2'), false,
  'an unflagged account cannot');
select is(public.account_can_own_team('00000000-0000-0000-0000-0000000009ff'), false,
  'an unknown account cannot');

select set_config('test.flagged',
  public.organization_create('00000000-0000-0000-0000-0000000001a1', 'Flagged')->>'id', true);
select set_config('test.plain',
  public.organization_create('00000000-0000-0000-0000-0000000001a2', 'Plain')->>'id', true);
select set_config('test.token',
  public.organization_invite('00000000-0000-0000-0000-0000000001a1',
    current_setting('test.flagged')::uuid, 'cy@example.com')->>'token', true);

select is(public.organization_team_enabled(current_setting('test.flagged')::uuid, null, null), true,
  'a team with a flagged owner is enabled, by organization');
select is(public.organization_team_enabled(current_setting('test.plain')::uuid, null, null), false,
  'a team without one is not');
select is(public.organization_team_enabled(null,
    (select id from public.organization_invites where org_id = current_setting('test.flagged')::uuid),
    null), true, 'by invite id');
select is(public.organization_team_enabled(null, null, current_setting('test.token')), true,
  'by invite token');
select is(public.organization_team_enabled(null, null, 'not-a-token'), false,
  'an unknown token is not enabled');
reset role;

select function_privs_are('public', 'account_can_own_team', array['uuid'], 'authenticated',
  array[]::text[], 'authenticated cannot call account_can_own_team');
select function_privs_are('public', 'organization_team_enabled', array['uuid', 'uuid', 'text'],
  'authenticated', array[]::text[], 'authenticated cannot call organization_team_enabled');

select * from finish();
rollback;
