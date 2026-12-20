-- Desktop sign-in tokens come only from create_desktop_token(): a random
-- token that expires in 5 minutes. 001's insert policy and 008's table
-- grants also let a signed-in client write its own row with any token and
-- any expiry, which exchange-desktop-token then turns into a session long
-- after a password change or sign-out everywhere. Clients keep read access
-- to their own unexpired tokens; the RPC (security definer) and the
-- service role (exchange-desktop-token) still write.

drop policy "Users can create own tokens" on public.desktop_auth_tokens;
revoke insert, update, delete on public.desktop_auth_tokens from anon, authenticated;

-- The token needs a signed-in user (auth.uid()), so anon has no use for it.
revoke execute on function public.create_desktop_token() from public, anon;
grant execute on function public.create_desktop_token() to authenticated;

-- Both bodies already qualify every name, so an empty search_path changes
-- nothing for them and keeps a caller's search_path out of the definer.
alter function public.create_desktop_token() set search_path = '';
alter function public.handle_new_user() set search_path = '';
