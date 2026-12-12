-- Teams are not open to everyone yet (083): only an account with
-- profiles.can_own_team creates an organization. The dashboard and desktop
-- only hid the create form, so anyone could call the organizations Edge
-- Function, create one and buy Team. Existing organizations are unaffected.
create or replace function public.organization_create(p_actor uuid, p_name text)
returns jsonb
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_name text := btrim(coalesce(p_name, ''));
  v_org public.organizations;
begin
  if not coalesce((select p.can_own_team from public.profiles p where p.id = p_actor), false) then
    raise exception 'Teams are not open to everyone yet.'
      using errcode = 'PT403', hint = 'team_owner_required';
  end if;
  if char_length(v_name) not between 1 and 100 then
    raise exception 'An organization name has 1 to 100 characters.'
      using errcode = 'PT400', hint = 'invalid_name';
  end if;

  insert into public.organizations (name) values (v_name) returning * into v_org;
  insert into public.organization_members (org_id, user_id, role)
  values (v_org.id, p_actor, 'owner');

  return jsonb_build_object('id', v_org.id, 'name', v_org.name);
end;
$$;
