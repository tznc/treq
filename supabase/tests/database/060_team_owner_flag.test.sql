-- profiles.can_own_team from 083_team_owner_flag.sql: off by default, and
-- only an admin sets it.
begin;
select plan(6);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000001a2', 'flag-plain@example.com');

select has_column('public', 'profiles', 'can_own_team', 'profiles has can_own_team');
select col_default_is('public', 'profiles', 'can_own_team', 'false', 'can_own_team defaults to false');
select col_not_null('public', 'profiles', 'can_own_team', 'can_own_team is never null');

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

select * from finish();
rollback;
