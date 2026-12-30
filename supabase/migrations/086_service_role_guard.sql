-- treq_internal.require_service_role() (044) passed whenever current_user
-- was postgres or supabase_admin. Its callers are security definer
-- functions owned by postgres, where current_user is always postgres, so
-- the guard never rejected anyone: only each function's REVOKE kept anon
-- and authenticated out. The role setting is what PostgREST sets from the
-- request's JWT role claim, and a security definer function does not
-- change it, so check that instead. A direct database session that has not
-- switched to an API role (migrations, pg_cron, the SQL editor) still
-- passes.
create or replace function treq_internal.require_service_role()
returns void
language plpgsql
set search_path = ''
as $$
declare
  v_role text := coalesce(nullif(current_setting('role', true), ''), 'none');
begin
  if v_role = 'service_role'
     or (v_role in ('none', 'postgres', 'supabase_admin') and session_user <> 'authenticator') then
    return;
  end if;
  raise exception 'service role required' using errcode = '42501';
end;
$$;

-- 008 (and the platform's defaults) make every new function and table in
-- public usable by anon, so a function created or re-created without its
-- own REVOKE is callable without signing in. New functions are no longer
-- granted to PUBLIC or anon, and new tables not to anon; authenticated and
-- service_role keep their defaults. Grant anon explicitly where needed.
alter default privileges for role postgres revoke execute on functions from public;
alter default privileges for role postgres in schema public revoke execute on functions from anon;
alter default privileges for role postgres in schema public
  revoke select, insert, update, delete on tables from anon;

-- No caller uses these without signing in: the web app and the desktop
-- call RPCs and read tables only with a user session, every policy on
-- these tables compares against auth.uid() (null for anon), and the three
-- functions need a user (create_desktop_token), run as a trigger
-- (handle_new_user) or check a column only signed-in users write
-- (is_remote_repo_list).
revoke execute on all functions in schema public from public, anon;
revoke all on all tables in schema public from anon;
