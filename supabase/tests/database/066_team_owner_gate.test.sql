-- organization_create from 089_team_owner_gate.sql: only an account with
-- profiles.can_own_team creates an organization.
begin;
select plan(3);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000066a1', 'gate-plain@example.com'),
  ('00000000-0000-0000-0000-0000000066a2', 'gate-allowed@example.com');
update public.profiles set can_own_team = true where id = '00000000-0000-0000-0000-0000000066a2';

set local role service_role;
select set_config('request.jwt.claims', '{"role":"service_role"}', true);
select throws_ok(
  $$select public.organization_create('00000000-0000-0000-0000-0000000066a1', 'No Flag')$$,
  'PT403', 'Teams are not open to everyone yet.', 'an account without can_own_team cannot create an organization');
select is((select count(*)::int from public.organization_members where user_id = '00000000-0000-0000-0000-0000000066a1'),
  0, 'and owns none');
select lives_ok(
  $$select public.organization_create('00000000-0000-0000-0000-0000000066a2', 'Flagged')$$,
  'an account with can_own_team creates one');
reset role;

select * from finish();
rollback;
