-- profiles.email is what teammates see as a member's address (dashboard and
-- desktop member lists), and 083 tells operators to match on it. 083 left
-- it writable by its user, so a member could show up as anyone. It now
-- mirrors auth.users.email: users keep update on their name and avatar only,
-- and an email change in Auth reaches the profile.

revoke update on public.profiles from authenticated;
grant update (full_name, avatar_url, updated_at) on public.profiles to authenticated;

create function treq_internal.sync_profile_email()
returns trigger
language plpgsql
security definer
set search_path = ''
as $$
begin
  update public.profiles set email = new.email, updated_at = now() where id = new.id;
  return null;
end;
$$;

revoke all on function treq_internal.sync_profile_email() from public, anon, authenticated;

create trigger on_auth_user_email_changed
  after update of email on auth.users
  for each row when (old.email is distinct from new.email)
  execute function treq_internal.sync_profile_email();

-- Undo addresses users already set on their own profile.
update public.profiles p
   set email = u.email, updated_at = now()
  from auth.users u
 where u.id = p.id and p.email is distinct from u.email;
