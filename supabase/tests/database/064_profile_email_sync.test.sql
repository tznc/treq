-- profiles.email from 087_profile_email_sync.sql: teammates see it as a
-- member's address, so it mirrors auth.users.email and users cannot set it.
begin;
select plan(4);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000064a1', 'real@example.com');

set local role authenticated;
select set_config('request.jwt.claims',
  '{"sub":"00000000-0000-0000-0000-0000000064a1","role":"authenticated"}', true);
select throws_ok(
  $$update public.profiles set email = 'cto@corp.example' where id = '00000000-0000-0000-0000-0000000064a1'$$,
  '42501', null, 'a user cannot change the email on their profile');
select lives_ok(
  $$update public.profiles set full_name = 'Real Name' where id = '00000000-0000-0000-0000-0000000064a1'$$,
  'a user still updates their name');
reset role;

update auth.users set email = 'changed@example.com' where id = '00000000-0000-0000-0000-0000000064a1';
select is((select email from public.profiles where id = '00000000-0000-0000-0000-0000000064a1'),
  'changed@example.com', 'an email change in Auth reaches the profile');
select is((select full_name from public.profiles where id = '00000000-0000-0000-0000-0000000064a1'),
  'Real Name', 'the sync leaves the rest of the profile alone');

select * from finish();
rollback;
