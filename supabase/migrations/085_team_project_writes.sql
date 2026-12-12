-- A team project reaches every member's agents: its prompt becomes their
-- "Project instructions" and each local context path becomes a path their
-- agent may read. 080 let any member write every team project, so one
-- member could plant instructions and read grants (`/`, `~/.ssh`) for the
-- whole team, or move a team project out of it. Now only owners and admins
-- (can_manage_organization_billing) create, change, move or delete a team
-- project; members read them. Personal projects stay owner-only (081).

drop policy organization_projects_member_all on public.organization_projects;

create policy organization_projects_member_read on public.organization_projects
  for select to authenticated
  using (public.is_organization_member(org_id));

-- An update must pass USING for the old row and WITH CHECK for the new one,
-- so moving a project needs owner or admin of both organizations, or the
-- personal owner on that side.
create policy organization_projects_manager_all on public.organization_projects
  for all to authenticated
  using (public.can_manage_organization_billing(org_id))
  with check (public.can_manage_organization_billing(org_id));

-- A context path of a team project means something on every member's
-- machine only as a web URL or a path inside the repository: no absolute,
-- home, drive or variable paths and no `..`.
create function public.is_team_context_path(p_path text)
returns boolean
language sql
immutable
set search_path = ''
as $$
  select p_path ~ '^https?://\S+$'
      or (p_path !~ '^[/\\~$]' and p_path !~ '^[A-Za-z]:' and p_path !~ '://'
          and p_path !~ '(^|[/\\])\.\.([/\\]|$)' and p_path !~ '[[:cntrl:]]');
$$;

create function public.is_context_path_list(p_paths jsonb, p_team boolean)
returns boolean
language sql
immutable
set search_path = ''
as $$
  select jsonb_typeof(p_paths) = 'array'
     and not exists (
       select 1 from jsonb_array_elements(p_paths) e
       where jsonb_typeof(e) <> 'string'
          or (p_team and not public.is_team_context_path(e #>> '{}'))
     );
$$;

revoke all on function public.is_team_context_path(text) from public, anon;
revoke all on function public.is_context_path_list(jsonb, boolean) from public, anon;
grant execute on function public.is_team_context_path(text) to authenticated, service_role;
grant execute on function public.is_context_path_list(jsonb, boolean) to authenticated, service_role;

-- Existing team projects lose the paths a member's agent should not read.
update public.organization_projects p
   set context_paths = coalesce((
         select jsonb_agg(e order by i) from jsonb_array_elements(p.context_paths) with ordinality as t(e, i)
          where jsonb_typeof(e) = 'string' and public.is_team_context_path(e #>> '{}')), '[]')
 where p.org_id is not null and not public.is_context_path_list(p.context_paths, true);

alter table public.organization_projects
  drop constraint organization_projects_context_paths_check,
  add constraint organization_projects_context_paths_check
    check (public.is_context_path_list(context_paths, org_id is not null)),
  -- Size bounds for new writes; rows written before are not checked.
  add constraint organization_projects_size_check
    check (char_length(prompt) <= 20000 and octet_length(repos::text) <= 16384
           and octet_length(context_paths::text) <= 32768) not valid;

-- created_by is the caller, and at most 500 projects per organization or
-- owner. An INSERT … ON CONFLICT of an existing id is an update, so it is
-- not counted.
create function treq_internal.organization_projects_guard()
returns trigger
language plpgsql
set search_path = ''
as $$
begin
  if tg_op = 'INSERT' then
    new.created_by := coalesce((select auth.uid()), new.created_by);
  else
    new.created_by := old.created_by;
  end if;
  if (tg_op = 'INSERT' and not exists (select 1 from public.organization_projects where id = new.id))
     or (tg_op = 'UPDATE' and (new.org_id is distinct from old.org_id
                               or new.owner_user_id is distinct from old.owner_user_id)) then
    if (select count(*) from public.organization_projects p
         where p.org_id = new.org_id or p.owner_user_id = new.owner_user_id) >= 500 then
      raise exception 'At most 500 projects per team or person.' using errcode = '54000';
    end if;
  end if;
  return new;
end;
$$;

create trigger organization_projects_guard
  before insert or update on public.organization_projects
  for each row execute function treq_internal.organization_projects_guard();

-- Every member's desktop pushes the team projects it pulled, and one failed
-- push ends its sync pass. So a member's push of a team project is skipped,
-- not refused, and the next pull restores the shared copy. Context paths a
-- team project may not hold are dropped rather than failing an owner's sync.
create or replace function public.put_organization_project(
  p_id uuid, p_org_id uuid, p_name text, p_repos jsonb, p_prompt text, p_context_paths jsonb
)
returns void
language plpgsql
security invoker
set search_path = ''
as $$
declare
  v_old_org uuid;
begin
  select org_id into v_old_org from public.organization_projects where id = p_id;
  if (p_org_id is not null and public.is_organization_member(p_org_id)
      and not public.can_manage_organization_billing(p_org_id))
     or (v_old_org is not null and not public.can_manage_organization_billing(v_old_org)) then
    return;
  end if;
  if p_org_id is not null and jsonb_typeof(p_context_paths) = 'array' then
    p_context_paths := coalesce((
      select jsonb_agg(e order by i) from jsonb_array_elements(p_context_paths) with ordinality as t(e, i)
       where jsonb_typeof(e) <> 'string' or public.is_team_context_path(e #>> '{}')), '[]');
  end if;
  insert into public.organization_projects (id, org_id, owner_user_id, name, repos, prompt, context_paths)
  values (p_id, p_org_id, case when p_org_id is null then (select auth.uid()) end,
          p_name, p_repos, p_prompt, p_context_paths)
  on conflict (id) do update
    set org_id = excluded.org_id, owner_user_id = excluded.owner_user_id, name = excluded.name,
        repos = excluded.repos, prompt = excluded.prompt,
        context_paths = excluded.context_paths, updated_at = now();
end;
$$;
