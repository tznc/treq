-- treq_internal.require_service_role() from 086_service_role_guard.sql: it
-- rejects anon and authenticated even inside a security definer function
-- (where current_user is always postgres), and still passes the service
-- role and direct database sessions (migrations, pg_cron). New functions in
-- public are not executable by anon by default, and anon can execute no
-- function and touch no table in public.
begin;
select plan(11);

-- The revoke on each service RPC is the first barrier; grant one here to
-- prove the guard is a second one.
grant execute on function public.admin_config_get(text) to anon, authenticated;

set local role authenticated;
select set_config('request.jwt.claims', '{"sub":"00000000-0000-0000-0000-0000000063a1","role":"authenticated"}', true);
select throws_ok($$select public.admin_config_get('list_prices')$$,
  '42501', 'service role required', 'the guard rejects authenticated inside a definer RPC');
reset role;

set local role anon;
select set_config('request.jwt.claims', '{"role":"anon"}', true);
select throws_ok($$select public.admin_config_get('list_prices')$$,
  '42501', 'service role required', 'the guard rejects anon inside a definer RPC');
reset role;

set local role service_role;
select set_config('request.jwt.claims', '{"role":"service_role"}', true);
select lives_ok($$select public.admin_config_get('list_prices')$$,
  'the guard passes the service role');
reset role;

select set_config('request.jwt.claims', '', true);
select lives_ok($$select public.admin_config_get('list_prices')$$,
  'the guard passes a direct postgres session (migrations, pg_cron)');
select lives_ok($$select treq_internal.require_service_role()$$,
  'the guard passes postgres when called directly');

-- Default privileges for functions created from now on.
create function public.zz_new_function() returns int language sql as 'select 1';
select ok(not has_function_privilege('anon', 'public.zz_new_function()', 'execute'),
  'a new public function is not executable by anon');
select ok(not exists (
    select 1 from pg_proc, aclexplode(proacl) a
     where oid = 'public.zz_new_function()'::regprocedure and a.grantee = 0),
  'a new public function is not granted to PUBLIC');
select ok(has_function_privilege('authenticated', 'public.zz_new_function()', 'execute'),
  'a new public function stays executable by authenticated');

revoke execute on function public.admin_config_get(text) from anon, authenticated;
drop function public.zz_new_function();

select is_empty(
  $$select p.oid::regprocedure::text from pg_proc p
     where p.pronamespace = 'public'::regnamespace
       and has_function_privilege('anon', p.oid, 'execute')$$,
  'anon can execute no function in public');
select is_empty(
  $$select c.relname::text from pg_class c
     where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'v', 'm', 'f', 'p')
       and (has_table_privilege('anon', c.oid, 'select, insert, update, delete')
            or has_any_column_privilege('anon', c.oid, 'select, insert, update'))$$,
  'anon has no privilege on any table or view in public');

create table public.zz_new_table (id int);
select ok(not has_table_privilege('anon', 'public.zz_new_table', 'select, insert, update, delete'),
  'a new public table is not open to anon');
drop table public.zz_new_table;

select * from finish();
rollback;
