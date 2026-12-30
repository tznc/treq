-- desktop_auth_tokens from 084_desktop_token_writes.sql: only
-- create_desktop_token() writes them, so a client cannot plant a token with
-- its own value and expiry. The RPC is for signed-in users only, and both
-- security definer functions from 001 pin search_path.
begin;
select plan(11);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000001b1', 'desktop-token@example.com');

set local role authenticated;
select set_config('request.jwt.claims',
  '{"sub":"00000000-0000-0000-0000-0000000001b1","role":"authenticated"}', true);

select throws_ok(
  $$insert into public.desktop_auth_tokens (user_id, token, expires_at)
    values ('00000000-0000-0000-0000-0000000001b1', 'backdoor-1', '2099-01-01')$$,
  '42501', null, 'a user cannot insert a desktop token directly');

select lives_ok($$select public.create_desktop_token()$$,
  'a signed-in user still creates a token through the RPC');

select is(
  (select count(*)::int from public.desktop_auth_tokens
    where expires_at <= now() + interval '5 minutes'),
  1, 'the user sees the RPC token, which expires within 5 minutes');

select throws_ok(
  $$update public.desktop_auth_tokens set expires_at = '2099-01-01'$$,
  '42501', null, 'a user cannot extend a desktop token');

select throws_ok(
  $$delete from public.desktop_auth_tokens$$,
  '42501', null, 'a user cannot delete desktop tokens');
reset role;

select ok(not has_function_privilege('anon', 'public.create_desktop_token()', 'execute'),
  'anon cannot execute create_desktop_token');
select ok(has_function_privilege('authenticated', 'public.create_desktop_token()', 'execute'),
  'authenticated can execute create_desktop_token');
select ok(not has_table_privilege('anon', 'public.desktop_auth_tokens', 'insert'),
  'anon has no insert on desktop_auth_tokens');
select ok(has_table_privilege('service_role', 'public.desktop_auth_tokens', 'update'),
  'service_role still spends tokens (exchange-desktop-token)');

select is(
  (select proconfig from pg_proc where oid = 'public.create_desktop_token()'::regprocedure),
  array['search_path=""'], 'create_desktop_token pins an empty search_path');
select is(
  (select proconfig from pg_proc where oid = 'public.handle_new_user()'::regprocedure),
  array['search_path=""'], 'handle_new_user pins an empty search_path');

select * from finish();
rollback;
