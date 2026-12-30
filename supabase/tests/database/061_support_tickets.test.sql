-- Support tickets from 084_support_tickets.sql: a signed-in user files one
-- through file_support_ticket; nobody reads or writes the table directly.
begin;
select plan(9);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-00000000061a', 'support-a@example.com');

select ok((select relrowsecurity from pg_class where oid = 'public.support_tickets'::regclass),
  'RLS enabled on public.support_tickets');

set local role anon;
select throws_ok($$ select public.file_support_ticket('app', 'help', null, null) $$,
  '42501', null, 'anon cannot file a ticket');
reset role;

set local role authenticated;
select set_config('request.jwt.claims',
  '{"sub":"00000000-0000-0000-0000-00000000061a","role":"authenticated"}', true);

select isnt(
  public.file_support_ticket('cli', 'Agent crashed', 'line 1', '{"os":"linux"}'::jsonb),
  null, 'a signed-in user files a ticket and gets its id');
select lives_ok($$ select public.file_support_ticket('app', 'No extras', null, null) $$,
  'logs and telemetry are optional');
select throws_ok($$ select public.file_support_ticket('app', '   ', null, null) $$,
  '23514', null, 'a blank description is refused');
select throws_ok($$ select public.file_support_ticket('email', 'hi', null, null) $$,
  '23514', null, 'an unknown source is refused');
select throws_ok($$ select public.file_support_ticket('app', 'big', repeat('x', 262145), null) $$,
  '23514', null, 'logs over 256 KiB are refused');
select throws_ok($$ select * from public.support_tickets $$,
  '42501', null, 'users cannot read the table directly');
reset role;

select is(
  (select count(*)::int from public.support_tickets
    where user_id = '00000000-0000-0000-0000-00000000061a' and source = 'cli'
      and body = 'Agent crashed' and logs = 'line 1' and telemetry = '{"os":"linux"}'::jsonb),
  1, 'the ticket is stored against the caller');

select * from finish();
rollback;
