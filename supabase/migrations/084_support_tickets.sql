-- Support tickets filed from the desktop app (Help > Contact Support) or the
-- CLI (`treq support`). Users file through file_support_ticket only; support
-- reads the table with the service role.

create table public.support_tickets (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references auth.users (id) on delete cascade,
  source text not null check (source in ('app', 'cli')),
  body text not null check (length(btrim(body)) between 1 and 20000),
  logs text check (octet_length(logs) <= 262144),
  telemetry jsonb check (octet_length(telemetry::text) <= 16384),
  created_at timestamptz not null default now()
);

create index support_tickets_user_id_idx on public.support_tickets (user_id);

alter table public.support_tickets enable row level security;
revoke all on public.support_tickets from anon, authenticated;

create function public.file_support_ticket(
  p_source text,
  p_body text,
  p_logs text default null,
  p_telemetry jsonb default null
)
returns uuid
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_user uuid := (select auth.uid());
  v_id uuid;
begin
  if v_user is null then
    raise exception 'not signed in' using errcode = '42501';
  end if;
  insert into public.support_tickets (user_id, source, body, logs, telemetry)
  values (v_user, p_source, p_body, p_logs, p_telemetry)
  returning id into v_id;
  return v_id;
end;
$$;

revoke all on function public.file_support_ticket(text, text, text, jsonb) from public, anon;
grant execute on function public.file_support_ticket(text, text, text, jsonb) to authenticated;
