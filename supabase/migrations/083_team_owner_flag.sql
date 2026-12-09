-- Who may own a team. Teams are not open to everyone yet: an admin turns
-- profiles.can_own_team on for an account, for example
--   update public.profiles set can_own_team = true where email = '...';
-- The dashboard and the desktop app read it to offer Team or a contact
-- card, and to show invites for a team whose owner has it.

alter table public.profiles
  add column can_own_team boolean not null default false;

-- "Users can update own profile" would let a user turn the flag on, so
-- users keep update on the other columns only.
revoke update on public.profiles from anon, authenticated;
grant update (email, full_name, avatar_url, updated_at) on public.profiles to authenticated;
