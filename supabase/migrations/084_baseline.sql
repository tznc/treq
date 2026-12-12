-- Baseline: the schema, grants, RLS policies, functions, triggers, extensions,
-- cron jobs and reference data produced by applying migrations
-- 001_profiles_and_subscriptions.sql through 083_team_owner_flag.sql in order.
-- It replaces them; their history is in git. Last version replaced: 083.
--
-- Generated with `supabase db dump --local` (CLI 3.0.0, Postgres 17) of a
-- stack with every old migration applied, plus the objects that dump leaves
-- out: the Vault placeholder for the Stripe wrapper, triggers on auth.users,
-- rows the old migrations inserted, and pg_cron jobs.
--
-- Production already ran the old migrations. Mark them reverted and this one
-- applied with `supabase migration repair` before `supabase db push`, or the
-- push stops on remote versions missing from this directory.

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

-- Every object below gets exactly the grants listed after it. Drop the API
-- roles' default privileges in public while creating them, so nothing else is
-- granted; the end of this file restores them. Objects belong to the role
-- running this file (postgres under the Supabase CLI).
CREATE TEMP TABLE "baseline_default_acl" AS
  SELECT d.defaclobjtype AS objtype, a.grantee::regrole::text AS grantee, a.privilege_type
  FROM pg_catalog.pg_default_acl d, pg_catalog.aclexplode(d.defaclacl) a
  WHERE d.defaclrole = current_user::regrole
    AND d.defaclnamespace = 'public'::regnamespace
    AND a.grantee IN ('anon'::regrole, 'authenticated'::regrole, 'service_role'::regrole);
ALTER DEFAULT PRIVILEGES IN SCHEMA "public" REVOKE ALL ON TABLES FROM "anon", "authenticated", "service_role";
ALTER DEFAULT PRIVILEGES IN SCHEMA "public" REVOKE ALL ON SEQUENCES FROM "anon", "authenticated", "service_role";
ALTER DEFAULT PRIVILEGES IN SCHEMA "public" REVOKE ALL ON FUNCTIONS FROM "anon", "authenticated", "service_role";

CREATE EXTENSION IF NOT EXISTS "pg_cron" WITH SCHEMA "pg_catalog";

COMMENT ON SCHEMA "public" IS 'standard public schema';

CREATE EXTENSION IF NOT EXISTS "pg_net" WITH SCHEMA "public";

CREATE SCHEMA IF NOT EXISTS "treq_internal";

CREATE EXTENSION IF NOT EXISTS "btree_gist" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "pg_jsonschema" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "pg_stat_statements" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "pgcrypto" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "pgmq";

CREATE EXTENSION IF NOT EXISTS "pgtap" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "supabase_vault" WITH SCHEMA "vault";

CREATE EXTENSION IF NOT EXISTS "uuid-ossp" WITH SCHEMA "extensions";

CREATE EXTENSION IF NOT EXISTS "wrappers" WITH SCHEMA "extensions";

CREATE OR REPLACE FUNCTION "public"."admin_config_get"("p_key" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return (select c.value from treq_internal.admin_config c where c.key = p_key);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."admin_config_set"("p_key" "text", "p_value" "jsonb") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  insert into treq_internal.admin_config (key, value) values (p_key, p_value)
  on conflict (key) do update set value = excluded.value;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."advance_migration"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb" DEFAULT NULL::"jsonb") RETURNS boolean
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  update public.sandbox_migrations
     set state = p_next_state,
         updated_at = now(),
         error = case when p_next_state in ('failed', 'rolled_back') then p_detail else error end
   where id = p_migration_id and state = p_expected_state;
  if not found then
    return false;
  end if;
  insert into public.sandbox_migration_steps (migration_id, from_state, to_state, detail)
  values (p_migration_id, p_expected_state, p_next_state, p_detail);
  return true;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."advance_migration_leased"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb", "p_owner" "text") RETURNS boolean
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  perform 1 from public.sandbox_migrations
   where id = p_migration_id and lease_owner = p_owner
   for update;
  if not found then
    return false;
  end if;
  return public.advance_migration(p_migration_id, p_expected_state, p_next_state, p_detail);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."billing_attach_customer"("p_owner_type" "text", "p_owner_id" "uuid", "p_customer_id" "text") RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_customer_id text;
begin
  if p_owner_type is null or p_owner_type not in ('user', 'organization') then
    raise exception 'unsupported billing owner type %', p_owner_type
      using errcode = 'invalid_parameter_value';
  end if;

  if (p_owner_type = 'user' and not exists (select 1 from auth.users u where u.id = p_owner_id))
    or (p_owner_type = 'organization'
        and not exists (select 1 from public.organizations o where o.id = p_owner_id)) then
    raise exception 'unknown billing owner %', p_owner_id;
  end if;

  insert into public.billing_customers (owner_type, owner_id, stripe_customer_id)
  values (p_owner_type, p_owner_id, p_customer_id)
  on conflict do nothing;

  select c.stripe_customer_id
    into v_customer_id
  from public.billing_customers c
  where c.owner_type = p_owner_type
    and c.owner_id = p_owner_id;

  if v_customer_id is null then
    raise exception 'Stripe customer % belongs to another owner', p_customer_id;
  end if;

  return v_customer_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."billing_record_checkout_completed"("p_event_id" "text", "p_customer_id" "text", "p_owner_type" "text", "p_owner_id" "uuid") RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_owner_type text;
  v_owner_id uuid;
begin
  if p_owner_type is null or p_owner_type not in ('user', 'organization') then
    raise exception 'unsupported billing owner type %', p_owner_type
      using errcode = 'invalid_parameter_value';
  end if;

  insert into public.billing_events (stripe_event_id, type)
  values (p_event_id, 'checkout.session.completed')
  on conflict (stripe_event_id) do nothing;
  if not found then
    return 'duplicate';
  end if;

  if (p_owner_type = 'user' and not exists (select 1 from auth.users u where u.id = p_owner_id))
    or (p_owner_type = 'organization'
        and not exists (select 1 from public.organizations o where o.id = p_owner_id)) then
    return 'unknown_owner';
  end if;

  insert into public.billing_customers (owner_type, owner_id, stripe_customer_id)
  values (p_owner_type, p_owner_id, p_customer_id)
  on conflict do nothing;

  select c.owner_type, c.owner_id
    into v_owner_type, v_owner_id
  from public.billing_customers c
  where c.stripe_customer_id = p_customer_id;

  if v_owner_type is distinct from p_owner_type
    or v_owner_id is distinct from p_owner_id then
    return 'owner_conflict';
  end if;

  update public.billing_subscriptions
  set owner_type = p_owner_type, owner_id = p_owner_id, updated_at = now()
  where stripe_customer_id = p_customer_id
    and owner_id is null;

  update public.billing_customers c
  set trial_used_at = now(), updated_at = now()
  where c.stripe_customer_id = p_customer_id
    and c.trial_used_at is null
    and exists (
      select 1
      from public.billing_subscriptions s
      where s.stripe_customer_id = p_customer_id
        and s.plan = 'pro'
        and s.trial_end is not null
    );

  return 'applied';
end;
$$;

CREATE OR REPLACE FUNCTION "public"."billing_record_subscription_event"("p_event_id" "text", "p_event_type" "text", "p_event_created" timestamp with time zone, "p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_current_period_start" timestamp with time zone DEFAULT NULL::timestamp with time zone) RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_owner_type text;
  v_owner_id uuid;
  v_written int;
begin
  if p_event_type not in (
    'customer.subscription.created',
    'customer.subscription.updated',
    'customer.subscription.deleted'
  ) then
    raise exception 'unsupported subscription event type %', p_event_type
      using errcode = 'invalid_parameter_value';
  end if;

  -- 042's same-second tie: two events from one second that disagree cannot
  -- be ordered, so the webhook writes a fresh read from Stripe instead.
  if p_event_type <> 'customer.subscription.deleted' and exists (
    select 1
    from public.billing_subscriptions s
    where s.stripe_subscription_id = p_subscription_id
      and s.stripe_event_created = p_event_created
      and s.status not in ('canceled', 'incomplete_expired')
      and (
        s.plan is distinct from p_plan
        or s.status is distinct from p_status
        or s.current_period_end is distinct from p_current_period_end
        or s.cancel_at_period_end is distinct from coalesce(p_cancel_at_period_end, false)
        or s.trial_end is distinct from p_trial_end
      )
  ) and not exists (
    select 1 from public.billing_events e where e.stripe_event_id = p_event_id
  ) then
    return 'tie';
  end if;

  insert into public.billing_events (stripe_event_id, type)
  values (p_event_id, p_event_type)
  on conflict (stripe_event_id) do nothing;
  if not found then
    return 'duplicate';
  end if;

  select c.owner_type, c.owner_id
    into v_owner_type, v_owner_id
  from public.billing_customers c
  where c.stripe_customer_id = p_customer_id;

  -- Pro belongs to a user and Team to an organization. Anything else (for
  -- example a portal price switch) needs a person, not a silent write that
  -- would drop or grant the wrong entitlement.
  if (v_owner_type = 'user' and p_plan <> 'pro')
    or (v_owner_type = 'organization' and p_plan <> 'team') then
    return 'owner_plan_mismatch';
  end if;

  insert into public.billing_subscriptions as s (
    stripe_subscription_id, stripe_customer_id, owner_type, owner_id, plan,
    status, current_period_start, current_period_end, cancel_at_period_end, trial_end,
    stripe_event_created
  )
  values (
    p_subscription_id, p_customer_id, v_owner_type, v_owner_id, p_plan,
    p_status, p_current_period_start, p_current_period_end, coalesce(p_cancel_at_period_end, false),
    p_trial_end, p_event_created
  )
  on conflict (stripe_subscription_id) do update set
    owner_type = coalesce(excluded.owner_type, s.owner_type),
    owner_id = coalesce(excluded.owner_id, s.owner_id),
    plan = excluded.plan,
    status = excluded.status,
    current_period_start = excluded.current_period_start,
    current_period_end = excluded.current_period_end,
    cancel_at_period_end = excluded.cancel_at_period_end,
    trial_end = excluded.trial_end,
    stripe_event_created = excluded.stripe_event_created,
    updated_at = now()
  where s.stripe_event_created <= excluded.stripe_event_created
    and s.status not in ('canceled', 'incomplete_expired');
  get diagnostics v_written = row_count;

  if p_plan = 'pro' and p_trial_end is not null then
    update public.billing_customers
    set trial_used_at = now(), updated_at = now()
    where stripe_customer_id = p_customer_id
      and trial_used_at is null;
  end if;

  -- Two live subscriptions of one plan for one owner mean a double charge
  -- (two checkouts completed before either webhook landed). Both are
  -- recorded, because Stripe bills both; the result makes the webhook alert.
  if v_written > 0
    and v_owner_id is not null
    and (
      select count(*)
      from public.billing_subscriptions s
      where s.owner_type = v_owner_type
        and s.owner_id = v_owner_id
        and s.plan = p_plan
        and s.status in ('trialing', 'active', 'past_due', 'incomplete', 'unpaid', 'paused')
    ) > 1 then
    return 'duplicate_subscription';
  end if;

  return case when v_written = 0 then 'stale' else 'applied' end;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."billing_record_subscription_snapshot"("p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_fetched_at" timestamp with time zone, "p_current_period_start" timestamp with time zone DEFAULT NULL::timestamp with time zone) RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_owner_type text;
  v_owner_id uuid;
  v_written int;
begin
  select c.owner_type, c.owner_id
    into v_owner_type, v_owner_id
  from public.billing_customers c
  where c.stripe_customer_id = p_customer_id;

  insert into public.billing_subscriptions as s (
    stripe_subscription_id, stripe_customer_id, owner_type, owner_id, plan,
    status, current_period_start, current_period_end, cancel_at_period_end, trial_end,
    stripe_event_created
  )
  values (
    p_subscription_id, p_customer_id, v_owner_type, v_owner_id, p_plan,
    p_status, p_current_period_start, p_current_period_end, coalesce(p_cancel_at_period_end, false),
    p_trial_end, p_fetched_at
  )
  on conflict (stripe_subscription_id) do update set
    owner_type = coalesce(excluded.owner_type, s.owner_type),
    owner_id = coalesce(excluded.owner_id, s.owner_id),
    plan = excluded.plan,
    status = excluded.status,
    current_period_start = excluded.current_period_start,
    current_period_end = excluded.current_period_end,
    cancel_at_period_end = excluded.cancel_at_period_end,
    trial_end = excluded.trial_end,
    stripe_event_created = excluded.stripe_event_created,
    updated_at = now()
  where s.stripe_event_created <= excluded.stripe_event_created
    and s.status not in ('canceled', 'incomplete_expired');
  get diagnostics v_written = row_count;

  return case when v_written = 0 then 'stale' else 'applied' end;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."billing_stale_subscriptions"("p_limit" integer) RETURNS SETOF "text"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select s.stripe_subscription_id
  from public.billing_subscriptions s
  where s.status in ('trialing', 'active', 'past_due')
    and s.current_period_end < now() - interval '1 day'
  order by s.current_period_end
  limit greatest(p_limit, 0);
$$;

CREATE OR REPLACE FUNCTION "public"."billing_trial_claimed"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return exists (
    select 1
      from auth.users u
      join public.billing_trial_claims t on t.email_key = treq_internal.trial_email_key(u.email)
     where u.id = p_user_id
  );
end;
$$;

CREATE OR REPLACE FUNCTION "public"."build_final_usage_reports"("p_user_id" "uuid", "p_until" timestamp with time zone) RETURNS integer
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_count int;
  -- No hour rounding and no grace: the account is going away, and its
  -- machines were deleted (billing closed) before this runs.
  v_cutoff timestamptz := least(p_until, now());
begin
  perform treq_internal.require_service_role();
  perform treq_internal.split_repriced_intervals(now());
  insert into public.usage_reports
    (identifier, owner_user_id, billing_org_id, hour, seconds, provider_cost_nanousd, billed_nanousd, byos_billed_nanousd)
  select b.owner_user_id::text || coalesce(':' || b.billing_org_id::text, '') || ':' || to_char(b.hour at time zone 'UTC', 'YYYY-MM-DD"T"HH24'),
         b.owner_user_id, b.billing_org_id, b.hour,
         round(sum(b.seconds))::int,
         round(sum(b.cost))::bigint,
         round(sum(b.billed))::bigint,
         round(sum(case when b.billing_mode = 'byos'
                        then b.billed
                        else 0 end))::bigint
    from (
      select u.owner_user_id, u.billing_org_id, h.hour, p.markup_bps, u.billing_mode,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour)) as seconds,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour))
             * case u.kind
                 when 'running' then p.running_nanousd_per_sec
                 else p.stopped_nanousd_per_gb_sec * coalesce(u.disk_gb, 0)
               end as cost,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour))
             * case u.kind
                 when 'running' then treq_internal.billed_running_nanousd_per_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.running_nanousd_per_sec, p.markup_bps, u.billing_mode))
                 else treq_internal.billed_stopped_nanousd_per_gb_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.stopped_nanousd_per_gb_sec, p.markup_bps, u.billing_mode)) * coalesce(u.disk_gb, 0)
               end as billed
        from public.usage_intervals u
        join public.machine_type_prices p on p.id = u.price_id
        cross join lateral generate_series(
          date_trunc('hour', u.started_at),
          least(coalesce(u.ended_at, v_cutoff), v_cutoff) - interval '1 microsecond',
          interval '1 hour') as h(hour)
       where u.started_at < v_cutoff
         and u.owner_user_id = p_user_id
    ) b
   where b.hour < v_cutoff and b.seconds > 0
   group by b.owner_user_id, b.billing_org_id, b.hour
  on conflict (identifier) do nothing;
  get diagnostics v_count = row_count;
  return v_count;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."build_usage_reports"("p_until" timestamp with time zone) RETURNS integer
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_count int;
  v_cutoff timestamptz := date_trunc('hour', p_until - interval '5 minutes');
begin
  perform treq_internal.require_service_role();
  perform treq_internal.split_repriced_intervals(now());
  insert into public.usage_reports
    (identifier, owner_user_id, billing_org_id, hour, seconds, provider_cost_nanousd, billed_nanousd, byos_billed_nanousd)
  select b.owner_user_id::text || coalesce(':' || b.billing_org_id::text, '') || ':' || to_char(b.hour at time zone 'UTC', 'YYYY-MM-DD"T"HH24'),
         b.owner_user_id, b.billing_org_id, b.hour,
         round(sum(b.seconds))::int,
         round(sum(b.cost))::bigint,
         round(sum(b.billed))::bigint,
         round(sum(case when b.billing_mode = 'byos'
                        then b.billed
                        else 0 end))::bigint
    from (
      select u.owner_user_id, u.billing_org_id, h.hour, p.markup_bps, u.billing_mode,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour)) as seconds,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour))
             * case u.kind
                 when 'running' then p.running_nanousd_per_sec
                 else p.stopped_nanousd_per_gb_sec * coalesce(u.disk_gb, 0)
               end as cost,
             extract(epoch from
               least(coalesce(u.ended_at, v_cutoff), h.hour + interval '1 hour', v_cutoff)
               - greatest(u.started_at, h.hour))
             * case u.kind
                 when 'running' then treq_internal.billed_running_nanousd_per_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.running_nanousd_per_sec, p.markup_bps, u.billing_mode))
                 else treq_internal.billed_stopped_nanousd_per_gb_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.stopped_nanousd_per_gb_sec, p.markup_bps, u.billing_mode)) * coalesce(u.disk_gb, 0)
               end as billed
        from public.usage_intervals u
        join public.machine_type_prices p on p.id = u.price_id
        cross join lateral generate_series(
          date_trunc('hour', u.started_at),
          least(coalesce(u.ended_at, v_cutoff), v_cutoff) - interval '1 microsecond',
          interval '1 hour') as h(hour)
       where u.started_at < v_cutoff
    ) b
   where b.hour < v_cutoff and b.seconds > 0
   group by b.owner_user_id, b.billing_org_id, b.hour
  on conflict (identifier) do nothing;
  get diagnostics v_count = row_count;
  return v_count;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."can_byos"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return treq_internal.user_can_byos(p_user_id);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."can_manage_organization_billing"("p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1 from public.organization_members m
    where m.org_id = p_org_id and m.user_id = (select auth.uid())
      and m.role in ('owner', 'admin')
  );
$$;

CREATE OR REPLACE FUNCTION "public"."cancel_open_migration"("p_instance_id" "uuid", "p_detail" "jsonb" DEFAULT NULL::"jsonb") RETURNS "uuid"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_id uuid;
  v_state text;
begin
  perform treq_internal.require_service_role();
  select id, state into v_id, v_state
    from public.sandbox_migrations
   where instance_id = p_instance_id
     and state not in ('completed', 'rolled_back', 'failed', 'cancelled')
   for update;
  if not found then
    return null;
  end if;
  update public.sandbox_migrations
     set state = 'cancelled', updated_at = now(), error = coalesce(p_detail, error)
   where id = v_id;
  insert into public.sandbox_migration_steps (migration_id, from_state, to_state, detail)
  values (v_id, v_state, 'cancelled', p_detail);
  return v_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."claim_sandbox_migrations"("p_owner" "text", "p_lease_sec" integer, "p_limit" integer, "p_migration_id" "uuid" DEFAULT NULL::"uuid") RETURNS TABLE("migration_id" "uuid")
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return query
  with picked as (
    select m.id
      from public.sandbox_migrations m
     where m.state in ('requested', 'preflight', 'target_provisioning', 'target_bootstrapped',
                       'verifying', 'cutover', 'source_retiring', 'rolling_back')
       and (p_migration_id is null or m.id = p_migration_id)
       and (m.lease_owner is null or m.lease_owner = p_owner or m.lease_expires_at < now())
     order by m.created_at
     limit greatest(p_limit, 0)
     for update skip locked
  )
  update public.sandbox_migrations m
     set lease_owner = p_owner,
         lease_expires_at = now() + make_interval(secs => p_lease_sec)
    from picked
   where m.id = picked.id
  returning m.id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."cloud_context_for"("p_user_id" "uuid") RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_org uuid;
begin
  perform treq_internal.require_service_role();
  v_org := treq_internal.user_billing_org(p_user_id);
  return jsonb_build_object('billing_org_id', v_org) || treq_internal.cloud_access(p_user_id, v_org);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."create_desktop_token"() RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    AS $$
declare
  new_token text;
begin
  new_token := gen_random_uuid()::text;
  insert into public.desktop_auth_tokens (user_id, token, expires_at)
  values (auth.uid(), new_token, now() + interval '5 minutes');
  return new_token;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."cutover_migration"("p_migration_id" "uuid", "p_target_placement_id" "uuid") RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_m public.sandbox_migrations;
  v_instance public.remote_instances;
begin
  perform treq_internal.require_service_role();
  select * into v_m from public.sandbox_migrations where id = p_migration_id for update;
  if not found then
    raise exception 'migration_not_found';
  end if;
  if v_m.state <> 'cutover' then
    raise exception 'migration_not_in_cutover';
  end if;
  select * into v_instance from public.remote_instances where id = v_m.instance_id for update;
  if v_instance.fence <> coalesce(v_m.expected_fence, v_instance.fence) then
    raise exception 'fence_mismatch';
  end if;
  if v_instance.active_placement_id is distinct from v_m.source_placement_id then
    raise exception 'source_not_active';
  end if;
  return public.cutover_placement(v_m.instance_id, p_target_placement_id, v_instance.fence);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."cutover_placement"("p_instance_id" "uuid", "p_target_placement_id" "uuid", "p_expected_fence" bigint) RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_instance public.remote_instances;
  v_target public.remote_instance_placements;
  v_now timestamptz := now();
begin
  perform treq_internal.require_service_role();
  select * into v_instance from public.remote_instances where id = p_instance_id for update;
  if not found then
    raise exception 'instance_not_found';
  end if;
  if v_instance.fence <> p_expected_fence then
    raise exception 'fence_mismatch';
  end if;
  select * into v_target from public.remote_instance_placements
   where id = p_target_placement_id and instance_id = p_instance_id for update;
  if not found or v_target.role <> 'candidate' then
    raise exception 'target_not_candidate';
  end if;

  update public.usage_intervals u
     set ended_at = v_now
    from public.remote_instance_placements p
   where u.placement_id = p.id
     and p.instance_id = p_instance_id
     and p.role = 'active'
     and u.ended_at is null;

  update public.remote_instance_placements
     set role = 'retiring', retired_at = v_now
   where instance_id = p_instance_id and role = 'active';
  update public.remote_instance_placements
     set role = 'active'
   where id = p_target_placement_id;

  update public.remote_instances
     set active_placement_id = v_target.id,
         provider_kind = v_target.provider_kind,
         provider_resource_id = v_target.provider_resource_id,
         machine_type_id = v_target.machine_type_id,
         tier_id = (select tier_id from public.provider_machine_types where id = v_target.machine_type_id),
         fence = fence + 1,
         updated_at = v_now
   where id = p_instance_id;

  perform public.set_placement_state(v_target.id, v_target.state);

  return v_instance.fence + 1;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."delete_org_provider_credential"("p_org_id" "uuid", "p_kind" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  if not exists (select 1 from public.organization_members m
                  where m.org_id = p_org_id and m.user_id = v_user and m.role = 'owner') then
    raise exception 'not_organization_owner';
  end if;
  perform 1 from public.remote_provider_credentials
    where owner_org_id = p_org_id and provider_kind = p_kind
    for update;
  if exists (
    select 1 from public.remote_instance_placements p
      join public.remote_provider_credentials c on c.id = p.credential_id
     where c.owner_org_id = p_org_id and c.provider_kind = p_kind
       and (p.role <> 'dead' or (p.provider_resource_id is not null and p.state <> 'deleted'))
  ) then
    raise exception 'credential_in_use';
  end if;
  delete from public.remote_provider_credentials
   where owner_org_id = p_org_id and provider_kind = p_kind;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."delete_provider_credential"("p_kind" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  -- Lock first: a concurrent placement insert holds or waits on a key share
  -- lock on this row, so the check below sees its placement.
  perform 1 from public.remote_provider_credentials
    where owner_user_id = v_user and provider_kind = p_kind and owner_org_id is null
    for update;
  if exists (
    select 1 from public.remote_instance_placements p
      join public.remote_provider_credentials c on c.id = p.credential_id
     where c.owner_user_id = v_user and c.provider_kind = p_kind and c.owner_org_id is null and (p.role <> 'dead'
            or (p.provider_resource_id is not null and p.state <> 'deleted'))
  ) then
    raise exception 'credential_in_use';
  end if;
  delete from public.remote_provider_credentials
   where owner_user_id = v_user and provider_kind = p_kind and owner_org_id is null;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."dismiss_notification"("p_id" "uuid") RETURNS "void"
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  update public.user_notifications
     set dismissed_at = now()
   where id = p_id and user_id = (select auth.uid()) and dismissed_at is null;
$$;

CREATE OR REPLACE FUNCTION "public"."expire_clone_failure_parks"("p_limit" integer DEFAULT 100) RETURNS TABLE("id" "uuid")
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return query
  with expired as (
    select m.id
      from public.sandbox_migrations m
     where m.state = 'awaiting_ack'
       and m.target_placement_id is not null
       and m.reason not in ('drain', 'retire')
       and m.deadline < now()
     order by m.deadline
     limit greatest(p_limit, 0)
     for update skip locked
  ), moved as (
    update public.sandbox_migrations m
       set state = 'rolling_back',
           error = jsonb_build_object('reason', 'park_expired', 'deadline', m.deadline),
           updated_at = now()
      from expired
     where m.id = expired.id and m.state = 'awaiting_ack'
    returning m.id, m.deadline
  ), logged as (
    insert into public.sandbox_migration_steps (migration_id, from_state, to_state, detail)
    select moved.id, 'awaiting_ack', 'rolling_back', jsonb_build_object('reason', 'park_expired', 'deadline', moved.deadline)
      from moved
    returning migration_id
  )
  select logged.migration_id from logged;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."gateway_secret_delete_vault"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from vault.secrets where id = old.secret_id;
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."gateway_secret_load"("p_placement_id" "uuid") RETURNS "text"
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select s.decrypted_secret
  from public.remote_gateway_secrets g
  join vault.decrypted_secrets s on s.id = g.secret_id
  where g.placement_id = p_placement_id;
$$;

CREATE OR REPLACE FUNCTION "public"."gateway_secret_save"("p_placement_id" "uuid", "p_secret" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_secret_id uuid;
begin
  select secret_id into v_secret_id
  from public.remote_gateway_secrets
  where placement_id = p_placement_id
  for update;

  if found then
    perform vault.update_secret(v_secret_id, p_secret);
    update public.remote_gateway_secrets set updated_at = now()
    where placement_id = p_placement_id;
    return;
  end if;

  insert into public.remote_gateway_secrets (placement_id, secret_id)
  values (
    p_placement_id,
    vault.create_secret(p_secret, 'treq-gateway:' || p_placement_id, 'treq-gateway secret for placement ' || p_placement_id)
  );
end;
$$;

CREATE OR REPLACE FUNCTION "public"."get_byos_catalog"() RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(jsonb_agg(jsonb_build_object(
           'provider_kind', c.provider_kind,
           'provider_name', sp.display_name,
           'credential_valid', c.invalid_at is null,
           'tier_id', t.tier_id,
           'machine_type_id', t.id,
           'regions', to_jsonb(t.regions),
           'provider_hourly_usd', round(p.running_nanousd_per_sec * 3600 / 1e9, 6),
           'hourly_usd', round(treq_internal.billed_running_nanousd_per_sec(t.id, 'byos', treq_internal.billed_nanousd(p.running_nanousd_per_sec, p.markup_bps, 'byos')) * 3600 / 1e9, 6)
         ) order by c.provider_kind, st.sort), '[]'::jsonb)
    from public.remote_provider_credentials c
    join public.sandbox_providers sp on sp.kind = c.provider_kind
    join lateral (
      select distinct on (m.tier_id) m.*
        from public.provider_machine_types m
       where m.provider_kind = c.provider_kind
       order by m.tier_id, m.selectable desc, m.id
    ) t on true
    join public.size_tiers st on st.id = t.tier_id
    join public.machine_type_prices p on p.id = treq_internal.current_price_id(t.id, now())
   where c.owner_user_id = (select auth.uid())
     and c.owner_org_id is null;
$$;

CREATE OR REPLACE FUNCTION "public"."get_cloud_profile"() RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
  v_org uuid;
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  select p.org_id into v_org from public.user_cloud_profiles p
   where p.user_id = v_user
     and exists (select 1 from public.organization_members m where m.org_id = p.org_id and m.user_id = v_user);
  return jsonb_build_object('org_id', v_org) || treq_internal.cloud_access(v_user, v_org);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."get_current_user_subscription"() RETURNS TABLE("plan" "text", "status" "text", "current_period_end" timestamp without time zone)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  with entitled_sub as (
    select s.status, s.current_period_end, s.cancel_at_period_end
    from public.billing_subscriptions s
    where treq_internal.subscription_entitles(s.status, s.current_period_end)
      and (
        (s.owner_type = 'user' and s.owner_id = (select auth.uid()) and s.plan = 'pro')
        or (
          s.owner_type = 'organization'
          and s.plan = 'team'
          and exists (
            select 1 from public.organization_members m
            where m.org_id = s.owner_id and m.user_id = (select auth.uid())
          )
        )
      )
    order by s.cancel_at_period_end, s.current_period_end desc nulls last
    limit 1
  )
  select
    case when public.has_pro((select auth.uid())) then 'pro' else 'free' end as plan,
    case
      when e.status is null then 'inactive'
      when e.cancel_at_period_end then 'canceled'
      else e.status
    end as status,
    (e.current_period_end at time zone 'utc') as current_period_end
  from (select 1) as _
  left join entitled_sub e on true;
$$;

CREATE OR REPLACE FUNCTION "public"."get_machine_catalog"() RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(jsonb_agg(tier order by sort), '[]'::jsonb)
    from (
      select st.sort, jsonb_build_object(
        'id', st.id,
        'label', st.label,
        'vcpu', st.vcpu,
        'ram_gib', st.ram_gib,
        'disk_gb', st.min_disk_gb,
        'regions', coalesce((
          select jsonb_agg(jsonb_build_object(
                   'region', d.region,
                   'machine_type_id', d.machine_type_id,
                   'hourly_usd', round(
                     treq_internal.billed_running_nanousd_per_sec(d.machine_type_id, 'managed', p.running_nanousd_per_sec * (10000 + p.markup_bps) / 10000.0) * 3600 / 1e9, 6)
                 ) order by d.region)
            from public.pro_provider_defaults d
            join public.machine_type_prices p
              on p.id = treq_internal.current_price_id(d.machine_type_id, now())
           where d.tier_id = st.id
        ), '[]'::jsonb)
      ) as tier
      from public.size_tiers st
    ) tiers;
$$;

CREATE OR REPLACE FUNCTION "public"."get_organization_cloud_settings"("p_org_id" "uuid") RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if not exists (select 1 from public.organization_members m
                  where m.org_id = p_org_id and m.user_id = (select auth.uid())) then
    raise exception 'not_organization_member';
  end if;
  return treq_internal.organization_cloud_settings_json(p_org_id);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."get_spend_status"() RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if (select auth.uid()) is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  return treq_internal.cloud_spend_status((select auth.uid()), now());
end;
$$;

CREATE OR REPLACE FUNCTION "public"."get_spend_status_for"("p_user_id" "uuid") RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return treq_internal.cloud_spend_status(p_user_id, now());
end;
$$;

CREATE OR REPLACE FUNCTION "public"."get_usage_summary"("p_from" timestamp with time zone, "p_to" timestamp with time zone) RETURNS TABLE("hour" timestamp with time zone, "seconds" integer, "billed_usd" numeric, "byos_billed_usd" numeric)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select r.hour, r.seconds, round(r.billed_nanousd / 1e9, 6), round(r.byos_billed_nanousd / 1e9, 6)
    from public.usage_reports r
   where r.owner_user_id = (select auth.uid())
     and r.hour >= p_from and r.hour < p_to
   order by r.hour;
$$;

CREATE OR REPLACE FUNCTION "public"."get_user_config"("p_scope" "text") RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select jsonb_build_object('version', s.version, 'files', s.files, 'created_at', s.created_at)
    from public.user_config_snapshots s
   where s.owner_user_id = (select auth.uid()) and s.scope = p_scope
   order by s.version desc
   limit 1;
$$;

CREATE OR REPLACE FUNCTION "public"."get_workspace_activity"() RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select jsonb_build_object(
    'instance_id', i.id,
    'status', i.status,
    'probed_at', a.probed_at,
    'probe_ok', a.probe_ok,
    'last_active_at', a.last_active_at,
    'idle_timeout_min', a.idle_timeout_min,
    'stops_at', case
      when i.status in ('ready', 'waking', 'degraded') and a.last_active_at is not null
        then a.last_active_at + make_interval(mins => a.idle_timeout_min)
    end,
    'active', coalesce((a.summary ->> 'active')::boolean, false),
    'reasons', coalesce(a.summary -> 'reasons', '[]'::jsonb),
    'processes', coalesce(a.summary -> 'processes', '[]'::jsonb),
    'pins', coalesce((
      select jsonb_agg(jsonb_build_object(
               'id', pin.id, 'pid', pin.pid, 'command', pin.command,
               'pattern', pin.pattern, 'expires_at', pin.expires_at) order by pin.created_at)
        from public.remote_process_pins pin
       where pin.instance_id = i.id and pin.expires_at > now()
    ), '[]'::jsonb)
  )
    from public.remote_instances i
    left join public.remote_instance_activity a on a.instance_id = i.id
   where i.owner_user_id = (select auth.uid())
     and i.status <> 'deleted'
   order by i.created_at desc
   limit 1;
$$;

CREATE OR REPLACE FUNCTION "public"."github_link_installation"("p_actor" "uuid", "p_installation_id" bigint, "p_account_login" "text", "p_account_type" "text", "p_account_avatar_url" "text", "p_app_id" integer) RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_org_id uuid;
begin
  insert into public.github_app_installations as i (
    id, account_login, account_type, account_avatar_url, app_id, linked_user_id, updated_at
  )
  values (
    p_installation_id, p_account_login, p_account_type, p_account_avatar_url, p_app_id, p_actor, now()
  )
  on conflict (id) do update set
    account_login = excluded.account_login,
    account_type = excluded.account_type,
    account_avatar_url = excluded.account_avatar_url,
    app_id = excluded.app_id,
    linked_user_id = excluded.linked_user_id,
    updated_at = now()
  where i.organization_id is null
    or treq_internal.organization_role(i.organization_id, p_actor) = 'owner'
  returning i.organization_id into v_org_id;

  if not found then
    return jsonb_build_object('result', 'organization_owner_required', 'organization_id', null);
  end if;
  return jsonb_build_object('result', 'linked', 'organization_id', v_org_id);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."github_user_tokens_delete_secrets"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from vault.secrets
  where id in (old.access_token_secret_id, old.refresh_token_secret_id);
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."github_user_tokens_load"("p_user_id" "uuid") RETURNS TABLE("access_token" "text", "refresh_token" "text", "expires_at" timestamp with time zone, "refresh_expires_at" timestamp with time zone, "updated_at" timestamp with time zone)
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select a.decrypted_secret, r.decrypted_secret, t.expires_at, t.refresh_expires_at, t.updated_at
  from public.github_user_tokens t
  join vault.decrypted_secrets a on a.id = t.access_token_secret_id
  left join vault.decrypted_secrets r on r.id = t.refresh_token_secret_id
  where t.user_id = p_user_id;
$$;

CREATE OR REPLACE FUNCTION "public"."github_user_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_refresh_expires_at" timestamp with time zone) RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_row public.github_user_tokens%rowtype;
  v_refresh uuid;
begin
  select * into v_row from public.github_user_tokens where user_id = p_user_id for update;

  if not found then
    insert into public.github_user_tokens
      (user_id, access_token_secret_id, refresh_token_secret_id, expires_at, refresh_expires_at)
    values (
      p_user_id,
      vault.create_secret(p_access_token, null, 'GitHub user token for ' || p_user_id),
      case when p_refresh_token is null then null
        else vault.create_secret(p_refresh_token, null, 'GitHub refresh token for ' || p_user_id) end,
      p_expires_at,
      p_refresh_expires_at
    );
    return;
  end if;

  perform vault.update_secret(v_row.access_token_secret_id, p_access_token);
  v_refresh := v_row.refresh_token_secret_id;
  if p_refresh_token is null then
    if v_refresh is not null then
      delete from vault.secrets where id = v_refresh;
      v_refresh := null;
    end if;
  elsif v_refresh is null then
    v_refresh := vault.create_secret(p_refresh_token, null, 'GitHub refresh token for ' || p_user_id);
  else
    perform vault.update_secret(v_refresh, p_refresh_token);
  end if;

  update public.github_user_tokens
  set refresh_token_secret_id = v_refresh,
      expires_at = p_expires_at,
      refresh_expires_at = p_refresh_expires_at,
      updated_at = now()
  where user_id = p_user_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."gtm_metrics"("p_from" "date", "p_to" "date") RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  window_start timestamptz;
  window_end timestamptz;
  joined bigint;
  unsubscribed bigint;
  active bigint;
begin
  if p_from is null or p_to is null or p_from > p_to then
    raise exception 'gtm_metrics needs from <= to, got % and %', p_from, p_to
      using errcode = '22023';
  end if;

  window_start := p_from::timestamp at time zone 'UTC';
  window_end := (p_to + 1)::timestamp at time zone 'UTC';

  if to_regclass('public.alpha_waitlist') is not null then
    select
      count(*) filter (where w.created_at >= window_start and w.created_at < window_end),
      count(*) filter (where w.unsubscribed_at >= window_start and w.unsubscribed_at < window_end),
      count(*) filter (where w.created_at < window_end
                         and (w.unsubscribed_at is null or w.unsubscribed_at >= window_end))
    into joined, unsubscribed, active
    from public.alpha_waitlist w;
  end if;

  return jsonb_build_object(
    'from', p_from,
    'to', p_to,
    'accounts_created', (
      select count(*) from auth.users u
      where not u.is_anonymous and u.created_at >= window_start and u.created_at < window_end
    ),
    'accounts_total', (
      select count(*) from auth.users u
      where not u.is_anonymous and u.created_at < window_end
    ),
    'github_app_installations_linked', (
      select count(distinct i.linked_user_id) from public.github_app_installations i
      where i.created_at < window_end
    ),
    'installations_total', (
      select count(*) from public.github_app_installations i
      where i.created_at < window_end
    ),
    'alpha_waitlist_joined', joined,
    'alpha_waitlist_unsubscribed', unsubscribed,
    'alpha_waitlist_active', active
  );
end;
$$;

CREATE OR REPLACE FUNCTION "public"."handle_new_user"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    AS $$
begin
  insert into public.profiles (id, email, full_name, avatar_url)
  values (
    new.id,
    new.email,
    coalesce(new.raw_user_meta_data ->> 'full_name', new.raw_user_meta_data ->> 'name'),
    coalesce(new.raw_user_meta_data ->> 'avatar_url', new.raw_user_meta_data ->> 'picture')
  );
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."has_cloud"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (p_user_id = (select auth.uid()) or current_setting('role', true) = 'service_role')
    and (treq_internal.cloud_access(p_user_id, treq_internal.user_billing_org(p_user_id))->>'entitled')::boolean,
    false);
$$;

CREATE OR REPLACE FUNCTION "public"."has_pro"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (
      p_user_id = (select auth.uid())
      or current_setting('role', true) = 'service_role'
    )
    and treq_internal.user_has_pro(p_user_id),
    false
  );
$$;

CREATE OR REPLACE FUNCTION "public"."installation_has_pro"("p_installation_id" bigint) RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (
      select case
        when i.organization_id is not null
          then treq_internal.organization_has_team(i.organization_id)
        else i.linked_user_id is not null and treq_internal.user_has_pro(i.linked_user_id)
      end
      from public.github_app_installations i
      where i.id = p_installation_id
    ),
    false
  );
$$;

CREATE OR REPLACE FUNCTION "public"."integration_secret_delete_vault"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from vault.secrets where id = old.secret_id;
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."integration_secret_load"("p_placement_id" "uuid") RETURNS "text"
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select s.decrypted_secret
  from public.remote_integration_secrets i
  join vault.decrypted_secrets s on s.id = i.secret_id
  where i.placement_id = p_placement_id;
$$;

CREATE OR REPLACE FUNCTION "public"."integration_secret_save"("p_placement_id" "uuid", "p_secret" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_secret_id uuid;
begin
  select secret_id into v_secret_id
  from public.remote_integration_secrets
  where placement_id = p_placement_id
  for update;

  if found then
    perform vault.update_secret(v_secret_id, p_secret);
    update public.remote_integration_secrets set updated_at = now()
    where placement_id = p_placement_id;
    return;
  end if;

  insert into public.remote_integration_secrets (placement_id, secret_id)
  values (
    p_placement_id,
    vault.create_secret(p_secret, 'treq-integration:' || p_placement_id,
      'treq integration secret for placement ' || p_placement_id)
  );
end;
$$;

CREATE OR REPLACE FUNCTION "public"."invoke_remote_admin"("p_action" "text") RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_url text;
  v_key text;
begin
  select decrypted_secret into v_url from vault.decrypted_secrets where name = 'remote_admin_url';
  select decrypted_secret into v_key from vault.decrypted_secrets where name = 'remote_admin_api_key';
  if v_url is null or v_key is null then
    return null;
  end if;
  return net.http_post(
    url := v_url,
    body := jsonb_build_object('action', p_action),
    headers := jsonb_build_object('content-type', 'application/json', 'x-admin-api-key', v_key),
    timeout_milliseconds := 300000
  );
end;
$$;

CREATE OR REPLACE FUNCTION "public"."is_organization_member"("p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1 from public.organization_members m
    where m.org_id = p_org_id and m.user_id = (select auth.uid())
  );
$$;

CREATE OR REPLACE FUNCTION "public"."is_organization_owner"("p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1 from public.organization_members m
    where m.org_id = p_org_id and m.user_id = (select auth.uid()) and m.role = 'owner'
  );
$$;

CREATE OR REPLACE FUNCTION "public"."is_remote_repo_list"("p_repos" "jsonb") RETURNS boolean
    LANGUAGE "sql" IMMUTABLE
    SET "search_path" TO ''
    AS $_$
  select jsonb_typeof(p_repos) = 'array'
     and not exists (
       select 1 from jsonb_array_elements(p_repos) e
       where jsonb_typeof(e) <> 'string'
          or not (e #>> '{}') ~ '^([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+|https://\S+|ssh://\S+|[A-Za-z0-9_.-]+@[A-Za-z0-9.-]+:\S+)$'
     );
$_$;

CREATE OR REPLACE FUNCTION "public"."linear_tokens_delete_secrets"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from vault.secrets
  where id in (old.access_token_secret_id, old.refresh_token_secret_id);
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."linear_tokens_load"("p_user_id" "uuid") RETURNS TABLE("access_token" "text", "refresh_token" "text", "expires_at" timestamp with time zone, "updated_at" timestamp with time zone)
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select a.decrypted_secret, r.decrypted_secret, t.expires_at, t.updated_at
  from public.linear_oauth_tokens t
  join vault.decrypted_secrets a on a.id = t.access_token_secret_id
  left join vault.decrypted_secrets r on r.id = t.refresh_token_secret_id
  where t.user_id = p_user_id;
$$;

CREATE OR REPLACE FUNCTION "public"."linear_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_workspace_id" "text" DEFAULT NULL::"text", "p_workspace_name" "text" DEFAULT NULL::"text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_row public.linear_oauth_tokens%rowtype;
  v_refresh uuid;
begin
  select * into v_row from public.linear_oauth_tokens where user_id = p_user_id for update;

  if not found then
    if p_workspace_id is null or p_workspace_name is null then
      raise exception 'linear_tokens_save: no Linear connection for %', p_user_id;
    end if;
    insert into public.linear_oauth_tokens
      (user_id, access_token_secret_id, refresh_token_secret_id, expires_at,
       linear_workspace_id, linear_workspace_name)
    values (
      p_user_id,
      vault.create_secret(p_access_token, null, 'Linear access token for ' || p_user_id),
      case
        when p_refresh_token is null then null
        else vault.create_secret(p_refresh_token, null, 'Linear refresh token for ' || p_user_id)
      end,
      p_expires_at,
      p_workspace_id,
      p_workspace_name
    );
    return;
  end if;

  perform vault.update_secret(v_row.access_token_secret_id, p_access_token);

  v_refresh := v_row.refresh_token_secret_id;
  if p_refresh_token is null then
    if v_refresh is not null then
      delete from vault.secrets where id = v_refresh;
      v_refresh := null;
    end if;
  elsif v_refresh is null then
    v_refresh := vault.create_secret(p_refresh_token, null, 'Linear refresh token for ' || p_user_id);
  else
    perform vault.update_secret(v_refresh, p_refresh_token);
  end if;

  update public.linear_oauth_tokens
  set
    refresh_token_secret_id = v_refresh,
    expires_at = p_expires_at,
    linear_workspace_id = coalesce(p_workspace_id, linear_workspace_id),
    linear_workspace_name = coalesce(p_workspace_name, linear_workspace_name),
    updated_at = now()
  where user_id = p_user_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."list_my_cloud_organizations"() RETURNS TABLE("org_id" "uuid", "name" "text", "role" "text", "has_team" boolean, "allow_managed" boolean, "allow_byos" boolean, "org_cap_usd" numeric, "member_cap_usd" numeric)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select o.id, o.name, m.role, treq_internal.organization_has_team(o.id),
         coalesce(s.allow_managed, false), coalesce(s.allow_byos, false),
         coalesce(s.org_cap_usd, 500), coalesce(s.member_cap_usd, 50)
    from public.organization_members m
    join public.organizations o on o.id = m.org_id
    left join public.organization_cloud_settings s on s.org_id = o.id
   where m.user_id = (select auth.uid())
   order by o.name, o.id;
$$;

CREATE OR REPLACE FUNCTION "public"."list_notifications"() RETURNS TABLE("id" "uuid", "kind" "text", "period" "text", "title" "text", "body" "text", "created_at" timestamp with time zone)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select n.id, n.kind, n.period, n.title, n.body, n.created_at
    from public.user_notifications n
   where n.user_id = (select auth.uid()) and n.dismissed_at is null
   order by n.created_at desc
   limit 50;
$$;

CREATE OR REPLACE FUNCTION "public"."list_org_provider_credentials"("p_org_id" "uuid") RETURNS TABLE("id" "uuid", "provider_kind" "text", "label" "text", "validated_at" timestamp with time zone, "invalid_at" timestamp with time zone, "created_at" timestamp with time zone)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select c.id, c.provider_kind, c.label, c.validated_at, c.invalid_at, c.created_at
    from public.remote_provider_credentials c
   where c.owner_org_id = p_org_id
     and exists (select 1 from public.organization_members m
                  where m.org_id = p_org_id and m.user_id = (select auth.uid()))
   order by c.provider_kind;
$$;

CREATE OR REPLACE FUNCTION "public"."list_provider_credentials"() RETURNS TABLE("id" "uuid", "provider_kind" "text", "label" "text", "validated_at" timestamp with time zone, "invalid_at" timestamp with time zone, "created_at" timestamp with time zone)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select c.id, c.provider_kind, c.label, c.validated_at, c.invalid_at, c.created_at
    from public.remote_provider_credentials c
   where c.owner_user_id = (select auth.uid())
     and c.owner_org_id is null
   order by c.provider_kind;
$$;

CREATE OR REPLACE FUNCTION "public"."list_user_config_scopes"() RETURNS TABLE("scope" "text", "version" bigint)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select s.scope, max(s.version)
    from public.user_config_snapshots s
   where s.owner_user_id = (select auth.uid())
   group by s.scope;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_accept_invite"("p_actor" "uuid", "p_token" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $_$
declare
  v_hash text;
  v_org_id uuid;
  v_invite public.organization_invites;
  v_org public.organizations;
  v_result text;
begin
  if p_token is null or p_token !~ '^[0-9a-f]{64}$' then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;
  v_hash := encode(sha256(convert_to(p_token, 'UTF8')), 'hex');

  select v.org_id into v_org_id from public.organization_invites v where v.token_hash = v_hash;
  if v_org_id is null then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  -- Same lock order as organization_invite: the organization, then the invite.
  select * into v_org from public.organizations o where o.id = v_org_id for update;
  select * into v_invite from public.organization_invites v where v.token_hash = v_hash for update;
  if v_invite.id is null then
    raise exception 'This invite link is not valid.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  if v_invite.accepted_at is not null then
    raise exception 'This invite has already been used.'
      using errcode = 'PT410', hint = 'invite_used';
  end if;
  if v_invite.revoked_at is not null then
    raise exception 'This invite was revoked. Ask an owner for a new link.'
      using errcode = 'PT410', hint = 'invite_revoked';
  end if;
  if v_invite.expires_at <= now() then
    raise exception 'This invite has expired. Ask an owner for a new link.'
      using errcode = 'PT410', hint = 'invite_expired';
  end if;

  if treq_internal.organization_role(v_org.id, p_actor) is not null then
    v_result := 'already_member';
  else
    insert into public.organization_members (org_id, user_id, role)
    values (v_org.id, p_actor, 'member');
    v_result := 'joined';
  end if;

  update public.organization_invites
  set accepted_at = now(), accepted_by = p_actor
  where id = v_invite.id;

  -- Joining a Team restores Pro now, so a cloud workspace lapse recorded
  -- earlier must not count toward its deletion.
  update public.remote_instances r
  set lapsed_at = null, updated_at = now()
  where r.owner_user_id = p_actor
    and r.lapsed_at is not null
    and r.status <> 'deleted'
    and treq_internal.user_has_pro(p_actor);

  return jsonb_build_object('organization_id', v_org.id, 'name', v_org.name, 'result', v_result);
end;
$_$;

CREATE OR REPLACE FUNCTION "public"."organization_attach_installation"("p_actor" "uuid", "p_org_id" "uuid", "p_installation_id" bigint) RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_installation public.github_app_installations;
begin
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  select * into v_installation
  from public.github_app_installations i
  where i.id = p_installation_id
  for update;

  if v_installation.id is not null and v_installation.organization_id = p_org_id then
    return 'already_attached';
  end if;
  if v_installation.id is null or v_installation.linked_user_id is distinct from p_actor then
    raise exception 'Link this GitHub App installation to your account first.'
      using errcode = 'PT404', hint = 'installation_not_found';
  end if;
  if v_installation.organization_id is not null then
    raise exception 'This installation already belongs to another organization.'
      using errcode = 'PT409', hint = 'installation_in_other_organization';
  end if;

  update public.github_app_installations i
  set organization_id = p_org_id, updated_at = now()
  where i.id = p_installation_id;
  return 'attached';
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_create"("p_actor" "uuid", "p_name" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_name text := btrim(coalesce(p_name, ''));
  v_org public.organizations;
begin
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

CREATE OR REPLACE FUNCTION "public"."organization_delete"("p_actor" "uuid", "p_org_id" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  if treq_internal.organization_has_team(p_org_id) then
    raise exception 'This organization has a Team subscription. Cancel it with Manage billing, then delete the organization once the subscription has ended.'
      using errcode = 'PT409', hint = 'team_subscription_active';
  end if;

  update public.github_app_installations i
  set organization_id = null, linked_user_id = p_actor, updated_at = now()
  where i.organization_id = p_org_id;

  delete from public.organization_invites v where v.org_id = p_org_id;
  delete from public.organization_members m where m.org_id = p_org_id;
  delete from public.organizations o where o.id = p_org_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_demote_owner"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_role text;
  v_successor uuid;
begin
  -- Lock first, so two owners demoting each other cannot both succeed.
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  v_role := treq_internal.organization_role(p_org_id, p_user_id);
  if v_role is null then
    raise exception 'That account is not a member of this organization.'
      using errcode = 'PT404', hint = 'member_not_found';
  end if;
  if v_role = 'member' then
    return 'already_member';
  end if;
  if (
    select count(*) from public.organization_members m
    where m.org_id = p_org_id and m.role = 'owner'
  ) <= 1 then
    raise exception 'An organization needs at least one owner. Make another member an owner first.'
      using errcode = 'PT409', hint = 'last_owner';
  end if;

  update public.organization_members m
  set role = 'member'
  where m.org_id = p_org_id and m.user_id = p_user_id;

  if p_actor <> p_user_id then
    v_successor := p_actor;
  else
    select m.user_id into v_successor
    from public.organization_members m
    where m.org_id = p_org_id and m.role = 'owner'
    order by m.created_at, m.user_id
    limit 1;
  end if;

  update public.github_app_installations i
  set linked_user_id = v_successor, updated_at = now()
  where i.organization_id = p_org_id
    and i.linked_user_id = p_user_id;

  return 'demoted';
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_has_team"("p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select treq_internal.organization_has_team(p_org_id);
$$;

CREATE OR REPLACE FUNCTION "public"."organization_invite"("p_actor" "uuid", "p_org_id" "uuid", "p_email" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $_$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_token text := encode(extensions.gen_random_bytes(32), 'hex');
  v_invite public.organization_invites;
begin
  perform treq_internal.require_organization_manager(p_org_id, p_actor);

  if char_length(v_email) > 320 or v_email !~ '^[^@[:space:]]+@[^@[:space:]]+\.[^@[:space:]]+$' then
    raise exception 'Enter a valid email address.'
      using errcode = 'PT400', hint = 'invalid_email';
  end if;

  perform 1 from public.organizations o where o.id = p_org_id for update;

  if exists (
    select 1
    from public.organization_members m
    join auth.users u on u.id = m.user_id
    where m.org_id = p_org_id and lower(u.email) = v_email
  ) then
    raise exception 'That address already belongs to a member.'
      using errcode = 'PT409', hint = 'already_member';
  end if;

  update public.organization_invites v
  set token_hash = encode(sha256(convert_to(v_token, 'UTF8')), 'hex'),
      invited_by = p_actor,
      expires_at = now() + interval '24 hours'
  where v.org_id = p_org_id
    and v.email = v_email
    and v.accepted_at is null
    and v.revoked_at is null
    and v.expires_at > now()
  returning * into v_invite;

  if not found then
    insert into public.organization_invites (org_id, email, token_hash, invited_by, expires_at)
    values (
      p_org_id, v_email, encode(sha256(convert_to(v_token, 'UTF8')), 'hex'), p_actor,
      now() + interval '24 hours'
    )
    returning * into v_invite;
  end if;

  return jsonb_build_object(
    'invite_id', v_invite.id,
    'email', v_invite.email,
    'expires_at', v_invite.expires_at,
    'token', v_token
  );
end;
$_$;

CREATE OR REPLACE FUNCTION "public"."organization_leave"("p_actor" "uuid", "p_org_id" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if treq_internal.organization_role(p_org_id, p_actor) is null then
    raise exception 'You are not a member of this organization.'
      using errcode = 'PT404', hint = 'not_member';
  end if;
  perform treq_internal.organization_drop_member(p_org_id, p_actor, null);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_promote_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_role text;
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_owner(p_org_id, p_actor);

  v_role := treq_internal.organization_role(p_org_id, p_user_id);
  if v_role is null then
    raise exception 'That account is not a member of this organization.'
      using errcode = 'PT404', hint = 'member_not_found';
  end if;
  if v_role = 'owner' then
    return 'already_owner';
  end if;

  update public.organization_members m
  set role = 'owner'
  where m.org_id = p_org_id and m.user_id = p_user_id;
  return 'promoted';
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_remove_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_organization_owner(p_org_id, p_actor);
  perform treq_internal.organization_drop_member(p_org_id, p_user_id, p_actor);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_revoke_invite"("p_actor" "uuid", "p_invite_id" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_org_id uuid;
begin
  select v.org_id into v_org_id from public.organization_invites v where v.id = p_invite_id;
  if v_org_id is null
    or treq_internal.organization_role(v_org_id, p_actor) not in ('owner', 'admin')
    or treq_internal.organization_role(v_org_id, p_actor) is null then
    raise exception 'Invite not found.'
      using errcode = 'PT404', hint = 'invite_not_found';
  end if;

  update public.organization_invites v
  set revoked_at = now()
  where v.id = p_invite_id
    and v.accepted_at is null
    and v.revoked_at is null;
  if not found then
    raise exception 'This invite was already accepted or revoked.'
      using errcode = 'PT409', hint = 'invite_not_pending';
  end if;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."organization_set_role"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid", "p_role" "text") RETURNS "text"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_role text;
begin
  if p_role is null or p_role not in ('admin', 'member') then
    raise exception 'Role must be admin or member. Use promote to make an owner.'
      using errcode = 'PT400', hint = 'invalid_role';
  end if;
  perform 1 from public.organizations o where o.id = p_org_id for update;
  perform treq_internal.require_organization_manager(p_org_id, p_actor);

  v_role := treq_internal.organization_role(p_org_id, p_user_id);
  if v_role is null then
    raise exception 'That account is not a member of this organization.'
      using errcode = 'PT404', hint = 'member_not_found';
  end if;
  if v_role = 'owner' then
    raise exception 'An owner''s role changes only through demote.'
      using errcode = 'PT403', hint = 'owner_role_locked';
  end if;
  if v_role = p_role then
    return 'unchanged';
  end if;

  update public.organization_members m
  set role = p_role
  where m.org_id = p_org_id and m.user_id = p_user_id;
  return 'updated';
end;
$$;

SET default_tablespace = '';

SET default_table_access_method = "heap";

CREATE TABLE IF NOT EXISTS "public"."remote_instance_placements" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "instance_id" "uuid" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "provider_kind" "text" NOT NULL,
    "machine_type_id" "text" NOT NULL,
    "region" "text" NOT NULL,
    "provider_resource_id" "text",
    "state" "text" DEFAULT 'provisioning'::"text" NOT NULL,
    "role" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "retired_at" timestamp with time zone,
    "credential_source" "text" DEFAULT 'managed'::"text" NOT NULL,
    "credential_id" "uuid",
    "billing_org_id" "uuid",
    CONSTRAINT "remote_instance_placements_credential_source_check" CHECK (("credential_source" = ANY (ARRAY['managed'::"text", 'byos'::"text"]))),
    CONSTRAINT "remote_instance_placements_managed_no_credential" CHECK ((("credential_source" = 'byos'::"text") OR ("credential_id" IS NULL))),
    CONSTRAINT "remote_instance_placements_role_check" CHECK (("role" = ANY (ARRAY['active'::"text", 'candidate'::"text", 'retiring'::"text", 'dead'::"text"])))
);

CREATE OR REPLACE FUNCTION "public"."orphaned_placements"("p_limit" integer) RETURNS SETOF "public"."remote_instance_placements"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return query
  select p.*
    from public.remote_instance_placements p
   where p.provider_resource_id is not null
     and ((p.role = 'dead' and p.state <> 'deleted')
          or (p.role = 'candidate'
              and p.created_at < now() - interval '1 hour'
              and not exists (
                select 1 from public.sandbox_migrations m
                 where m.instance_id = p.instance_id
                   and m.state not in ('completed', 'rolled_back', 'failed', 'cancelled'))))
   order by p.created_at
   limit greatest(p_limit, 0);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."provider_credential_load_for_placement"("p_placement_id" "uuid") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_source text;
  v_credential uuid;
  v_vault uuid;
  v_key text;
begin
  perform treq_internal.require_service_role();
  select p.credential_source, p.credential_id
    into v_source, v_credential
    from public.remote_instance_placements p
   where p.id = p_placement_id;
  if not found then
    return null;
  end if;
  if v_credential is not null then
    select c.vault_secret_id into v_vault
      from public.remote_provider_credentials c
     where c.id = v_credential
       for share;
    if v_vault is not null then
      select s.decrypted_secret into v_key from vault.decrypted_secrets s where s.id = v_vault;
    end if;
  end if;
  return jsonb_build_object('credential_source', v_source, 'credential_id', v_credential, 'key', v_key);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."provider_credential_mark_invalid"("p_credential_id" "uuid", "p_key" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  update public.remote_provider_credentials c
     set validated_at = null, invalid_at = now()
   where c.id = p_credential_id
     and exists (select 1 from vault.decrypted_secrets s
                  where s.id = c.vault_secret_id and s.decrypted_secret = p_key);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."provider_credential_save"("p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_row public.remote_provider_credentials;
begin
  perform treq_internal.require_service_role();
  if not treq_internal.user_can_byos(p_user_id) then
    raise exception 'byos_not_allowed';
  end if;
  if p_kind is null or p_kind = 'local'
     or not exists (select 1 from public.sandbox_providers where kind = p_kind) then
    raise exception 'byos_kind_unsupported';
  end if;
  if p_key is null or length(p_key) = 0 then
    raise exception 'byos_key_required';
  end if;
  -- With no row yet, `for update` below locks nothing: two first saves
  -- would both insert and the loser fail on Vault's unique secret name.
  perform pg_advisory_xact_lock(hashtextextended('treq-byos:' || p_user_id || ':' || p_kind, 0));

  select * into v_row from public.remote_provider_credentials
   where owner_user_id = p_user_id and provider_kind = p_kind and owner_org_id is null
   for update;
  if found then
    perform vault.update_secret(v_row.vault_secret_id, p_key);
    update public.remote_provider_credentials
       set label = p_label, validated_at = now(), invalid_at = null
     where id = v_row.id
    returning * into v_row;
  else
    insert into public.remote_provider_credentials
      (owner_user_id, provider_kind, vault_secret_id, label, validated_at)
    values (p_user_id, p_kind,
            vault.create_secret(p_key, 'treq-byos:' || p_user_id || ':' || p_kind,
                                'BYOS provider key'),
            p_label, now())
    returning * into v_row;
  end if;
  return jsonb_build_object('id', v_row.id, 'provider_kind', v_row.provider_kind, 'label', v_row.label,
                            'validated_at', v_row.validated_at, 'invalid_at', v_row.invalid_at,
                            'created_at', v_row.created_at);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."provider_credential_save_org"("p_org_id" "uuid", "p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_row public.remote_provider_credentials;
begin
  perform treq_internal.require_service_role();
  if not exists (select 1 from public.organization_members m
                  where m.org_id = p_org_id and m.user_id = p_user_id and m.role = 'owner') then
    raise exception 'not_organization_owner';
  end if;
  if not treq_internal.organization_has_team(p_org_id) then
    raise exception 'byos_not_allowed';
  end if;
  if p_kind is null or p_kind = 'local'
     or not exists (select 1 from public.sandbox_providers where kind = p_kind) then
    raise exception 'byos_kind_unsupported';
  end if;
  if p_key is null or length(p_key) = 0 then
    raise exception 'byos_key_required';
  end if;
  perform pg_advisory_xact_lock(hashtextextended('treq-byos-org:' || p_org_id || ':' || p_kind, 0));

  select * into v_row from public.remote_provider_credentials
   where owner_org_id = p_org_id and provider_kind = p_kind
   for update;
  if found then
    perform vault.update_secret(v_row.vault_secret_id, p_key);
    update public.remote_provider_credentials
       set label = p_label, validated_at = now(), invalid_at = null
     where id = v_row.id
    returning * into v_row;
  else
    insert into public.remote_provider_credentials
      (owner_user_id, owner_org_id, provider_kind, vault_secret_id, label, validated_at)
    values (null, p_org_id, p_kind,
            vault.create_secret(p_key, 'treq-byos-org:' || p_org_id || ':' || p_kind, 'BYOS organization provider key'),
            p_label, now())
    returning * into v_row;
  end if;
  return jsonb_build_object('id', v_row.id, 'org_id', v_row.owner_org_id, 'provider_kind', v_row.provider_kind,
                            'label', v_row.label, 'validated_at', v_row.validated_at,
                            'invalid_at', v_row.invalid_at, 'created_at', v_row.created_at);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."prune_expired_organization_invites"() RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  deleted_count bigint;
begin
  delete from public.organization_invites v
  where v.accepted_at is null
    and v.expires_at < now();
  get diagnostics deleted_count = row_count;
  return deleted_count;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."prune_remote_audit_events"() RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  deleted_count bigint;
  base_days integer;
  team_days integer;
begin
  select c.retention_days, c.team_retention_days
  into base_days, team_days
  from public.remote_audit_retention_config c
  where c.id = true;
  base_days := coalesce(base_days, 1);
  team_days := coalesce(team_days, 7);

  delete from public.remote_audit_events e
  where e.created_at < now() - make_interval(days => case
    when exists (
      select 1
      from public.organization_members m
      where m.user_id = e.owner_user_id
        and treq_internal.organization_has_team(m.org_id)
    ) then team_days
    else base_days
  end);

  get diagnostics deleted_count = row_count;
  return deleted_count;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."put_organization_project"("p_id" "uuid", "p_org_id" "uuid", "p_name" "text", "p_repos" "jsonb", "p_prompt" "text", "p_context_paths" "jsonb") RETURNS "void"
    LANGUAGE "sql"
    SET "search_path" TO ''
    AS $$
  insert into public.organization_projects (id, org_id, owner_user_id, name, repos, prompt, context_paths)
  values (p_id, p_org_id, case when p_org_id is null then (select auth.uid()) end,
          p_name, p_repos, p_prompt, p_context_paths)
  on conflict (id) do update
    set org_id = excluded.org_id, owner_user_id = excluded.owner_user_id, name = excluded.name,
        repos = excluded.repos, prompt = excluded.prompt,
        context_paths = excluded.context_paths, updated_at = now();
$$;

CREATE OR REPLACE FUNCTION "public"."put_user_config"("p_scope" "text", "p_expected_version" bigint, "p_files" "jsonb") RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_owner uuid := (select auth.uid());
  v_latest bigint;
begin
  if v_owner is null then
    raise exception 'not signed in' using errcode = '42501';
  end if;
  if char_length(p_scope) > 256 then
    raise exception 'config_scope_too_long';
  end if;
  -- Serialize per owner so two new scopes cannot both pass the count.
  perform pg_advisory_xact_lock(hashtext('treq-config-scopes:' || v_owner::text));
  perform pg_advisory_xact_lock(hashtext(v_owner::text || p_scope));
  select coalesce(max(version), 0) into v_latest
    from public.user_config_snapshots
   where owner_user_id = v_owner and scope = p_scope;
  if v_latest <> p_expected_version then
    raise exception 'version_conflict';
  end if;
  if v_latest = 0 and (
    select count(distinct s.scope) from public.user_config_snapshots s where s.owner_user_id = v_owner
  ) >= 100 then
    raise exception 'config_scope_limit';
  end if;
  insert into public.user_config_snapshots (owner_user_id, scope, version, files)
  values (v_owner, p_scope, v_latest + 1, p_files);
  -- Keep the last 20 versions per scope.
  delete from public.user_config_snapshots
   where owner_user_id = v_owner and scope = p_scope and version <= v_latest + 1 - 20;
  return v_latest + 1;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."recompute_pro_defaults"() RETURNS integer
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_count int;
begin
  perform treq_internal.require_service_role();
  -- pg-safeupdate (loaded for PostgREST) rejects a DELETE with no WHERE.
  delete from public.pro_provider_defaults where true;
  with admitted as (
    select t.*, p.running_nanousd_per_sec
      from public.provider_machine_types t
      join public.sandbox_providers sp on sp.kind = t.provider_kind
      join public.machine_type_prices p
        on p.id = treq_internal.current_price_id(t.id, now())
     where t.selectable
       and sp.status = 'active'
       and sp.health <> 'down'
  ), regions as (
    select distinct r.region from admitted a cross join lateral unnest(a.regions) as r(region)
  )
  insert into public.pro_provider_defaults (tier_id, region, machine_type_id)
  select distinct on (a.tier_id, r.region) a.tier_id, r.region, a.id
    from admitted a
    join regions r on r.region = any(a.regions) or a.provider_kind = 'boat'
   order by a.tier_id, r.region, a.provider_kind <> 'boat', a.running_nanousd_per_sec, a.id;
  get diagnostics v_count = row_count;
  return v_count;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."record_user_notification"("p_user_id" "uuid", "p_kind" "text", "p_period" "text", "p_title" "text", "p_body" "text") RETURNS boolean
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_count int;
begin
  perform treq_internal.require_service_role();
  insert into public.user_notifications (user_id, kind, period, title, body)
  values (p_user_id, p_kind, p_period, p_title, p_body)
  on conflict (user_id, kind, period) do nothing;
  get diagnostics v_count = row_count;
  return v_count > 0;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."release_sandbox_migration"("p_migration_id" "uuid", "p_owner" "text") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  update public.sandbox_migrations
     set lease_owner = null, lease_expires_at = null
   where id = p_migration_id and lease_owner = p_owner;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."remote_claim_lapsed_deletion"("p_instance_id" "uuid") RETURNS boolean
    LANGUAGE "sql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  with claimed as (
    update public.remote_instances i
    set status = 'deleting', updated_at = now()
    where i.id = p_instance_id
      and i.status <> 'deleted'
      and i.lapsed_at is not null
      and i.lapsed_at <= now() - interval '30 days'
      and not treq_internal.instance_cloud_entitled(i.owner_user_id, i.billing_org_id)
    returning 1
  )
  select exists (select 1 from claimed);
$$;

CREATE OR REPLACE FUNCTION "public"."remote_enforce_same_owner"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $_$
declare
  i int := 0;
  ref_column text;
  ref_table regclass;
  ref_id uuid;
  ref_owner uuid;
begin
  while i < tg_nargs loop
    ref_column := tg_argv[i];
    ref_table := tg_argv[i + 1]::regclass;
    ref_id := (to_jsonb(new) ->> ref_column)::uuid;

    if ref_id is not null then
      ref_owner := null;
      execute format('select owner_user_id from %s where id = $1', ref_table)
        into ref_owner
        using ref_id;

      -- A missing row is left for the foreign key itself to reject. Every
      -- referenced table has a not-null owner_user_id, so a null here means
      -- no row. (EXECUTE does not set FOUND, so FOUND cannot be used.)
      if ref_owner is not null and ref_owner <> new.owner_user_id then
        raise exception '%.% must reference a row owned by the same user',
          tg_table_name, ref_column
          using errcode = '42501';
      end if;
    end if;

    i := i + 2;
  end loop;

  return new;
end;
$_$;

CREATE OR REPLACE FUNCTION "public"."remote_idle_candidates"() RETURNS TABLE("instance_id" "uuid", "owner_user_id" "uuid", "placement_id" "uuid", "provider_kind" "text", "provider_resource_id" "text", "state" "text", "last_state" "text", "last_active_at" timestamp with time zone, "probe_failures" integer, "migration_open" boolean, "migration_state" "text")
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return query
  select i.id, i.owner_user_id, p.id, p.provider_kind, p.provider_resource_id, p.state,
         a.last_state, a.last_active_at, coalesce(a.probe_failures, 0),
         m.state is not null, m.state
    from public.remote_instances i
    join public.remote_instance_placements p on p.id = i.active_placement_id
    left join public.remote_instance_activity a on a.instance_id = i.id
    left join public.sandbox_migrations m
      on m.instance_id = i.id
     and m.state not in ('completed', 'rolled_back', 'failed', 'cancelled')
   where p.role = 'active'
     and p.provider_resource_id is not null
     and p.state in ('ready', 'waking', 'degraded', 'suspended')
   order by i.id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."remote_lapse_candidates"() RETURNS TABLE("instance_id" "uuid", "owner_user_id" "uuid", "status" "text", "provider_resource_id" "text", "lapsed_at" timestamp with time zone, "owner_has_pro" boolean)
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select i.id, i.owner_user_id, i.status, i.provider_resource_id, i.lapsed_at, e.has_pro
  from public.remote_instances i
  cross join lateral (
    select treq_internal.instance_cloud_entitled(i.owner_user_id, i.billing_org_id) as has_pro
  ) e
  where i.status <> 'deleted'
    and (i.lapsed_at is not null or not e.has_pro)
  order by i.lapsed_at nulls first, i.id;
$$;

CREATE OR REPLACE FUNCTION "public"."remote_sync_instance_lapse"("p_instance_id" "uuid") RETURNS timestamp with time zone
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_lapsed_at timestamptz;
begin
  update public.remote_instances i
  set lapsed_at = case
        when treq_internal.instance_cloud_entitled(i.owner_user_id, i.billing_org_id) then null
        else coalesce(i.lapsed_at, now())
      end,
      updated_at = now()
  where i.id = p_instance_id
    and i.status <> 'deleted'
  returning i.lapsed_at into v_lapsed_at;
  return v_lapsed_at;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."renew_sandbox_migration_lease"("p_migration_id" "uuid", "p_owner" "text", "p_lease_sec" integer) RETURNS boolean
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  update public.sandbox_migrations
     set lease_expires_at = now() + make_interval(secs => p_lease_sec)
   where id = p_migration_id and lease_owner = p_owner;
  return found;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."reverse_cutover"("p_instance_id" "uuid", "p_migration_id" "uuid", "p_detail" "jsonb" DEFAULT NULL::"jsonb") RETURNS bigint
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_instance public.remote_instances;
  v_m public.sandbox_migrations;
  v_source public.remote_instance_placements;
  v_fence bigint;
begin
  perform treq_internal.require_service_role();
  select * into v_instance from public.remote_instances where id = p_instance_id for update;
  if not found then
    raise exception 'instance_not_found';
  end if;
  select * into v_m from public.sandbox_migrations
   where id = p_migration_id and instance_id = p_instance_id
   for update;
  if not found or v_m.state <> 'completed' then
    raise exception 'migration_not_completed';
  end if;
  if exists (
    select 1 from public.sandbox_migrations
     where instance_id = p_instance_id
       and state not in ('completed', 'rolled_back', 'failed', 'cancelled')
  ) then
    raise exception 'migration_open';
  end if;
  -- Locks the source against destroy_retired_placements' claim.
  select * into v_source from public.remote_instance_placements
   where id = v_m.source_placement_id
   for update;
  if not found or v_source.role <> 'retiring' then
    raise exception 'source_not_retiring';
  end if;
  if v_instance.active_placement_id is distinct from v_m.target_placement_id then
    raise exception 'target_not_active';
  end if;

  update public.remote_instance_placements
     set role = 'candidate', retired_at = null
   where id = v_source.id;
  v_fence := public.cutover_placement(p_instance_id, v_source.id, v_instance.fence);
  perform public.set_placement_state(v_source.id, 'ready');

  update public.sandbox_migrations
     set state = 'rolled_back', updated_at = now(), error = p_detail
   where id = p_migration_id;
  insert into public.sandbox_migration_steps (migration_id, from_state, to_state, detail)
  values (p_migration_id, 'completed', 'rolled_back', p_detail);
  return v_fence;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."rollback_user_resizes"("p_user_id" "uuid") RETURNS TABLE("migration_id" "uuid")
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_m record;
begin
  perform treq_internal.require_service_role();
  for v_m in
    select id, state from public.sandbox_migrations
     where owner_user_id = p_user_id
       and reason = 'user_resize'
       and state in ('requested', 'preflight', 'awaiting_ack', 'target_provisioning',
                     'target_bootstrapped', 'verifying')
     for update
  loop
    update public.sandbox_migrations
       set state = 'rolling_back', updated_at = now()
     where id = v_m.id;
    insert into public.sandbox_migration_steps (migration_id, from_state, to_state, detail)
    values (v_m.id, v_m.state, 'rolling_back', '{"reason":"spend_cap"}');
    migration_id := v_m.id;
    return next;
  end loop;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."set_cloud_profile"("p_org_id" "uuid") RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  if p_org_id is not null and not exists (
    select 1 from public.organization_members m where m.org_id = p_org_id and m.user_id = v_user
  ) then
    raise exception 'not_organization_member';
  end if;
  insert into public.user_cloud_profiles (user_id, org_id, updated_at)
  values (v_user, p_org_id, now())
  on conflict (user_id) do update set org_id = excluded.org_id, updated_at = excluded.updated_at;
  return public.get_cloud_profile();
end;
$$;

CREATE OR REPLACE FUNCTION "public"."set_machine_type_price"("p_machine_type_id" "text", "p_running_nanousd_per_sec" bigint, "p_stopped_nanousd_per_gb_sec" bigint DEFAULT 0, "p_effective_from" timestamp with time zone DEFAULT "now"()) RETURNS "uuid"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_open public.machine_type_prices;
  v_id uuid;
begin
  perform treq_internal.require_service_role();
  select * into v_open
    from public.machine_type_prices
   where machine_type_id = p_machine_type_id and effective_to is null
   for update;
  if found then
    if v_open.effective_from >= p_effective_from then
      raise exception 'effective_from must be after the current price';
    end if;
    update public.machine_type_prices set effective_to = p_effective_from where id = v_open.id;
  end if;
  insert into public.machine_type_prices
    (machine_type_id, running_nanousd_per_sec, stopped_nanousd_per_gb_sec, markup_bps, effective_from)
  values
    (p_machine_type_id, p_running_nanousd_per_sec, coalesce(p_stopped_nanousd_per_gb_sec, 0),
     coalesce(v_open.markup_bps, 2000), p_effective_from)
  returning id into v_id;
  perform treq_internal.split_repriced_intervals(now());
  perform public.recompute_pro_defaults();
  return v_id;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."set_organization_cloud_settings"("p_org_id" "uuid", "p_allow_managed" boolean, "p_allow_byos" boolean, "p_org_cap_usd" numeric, "p_member_cap_usd" numeric) RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  if not exists (select 1 from public.organization_members m
                  where m.org_id = p_org_id and m.user_id = v_user and m.role = 'owner') then
    raise exception 'not_organization_owner';
  end if;
  if p_org_cap_usd is null or p_org_cap_usd < 5 or p_member_cap_usd is null or p_member_cap_usd < 5 then
    raise exception 'spend_cap_too_low';
  end if;
  if p_org_cap_usd > treq_internal.org_spend_cap_max_usd()
     or p_member_cap_usd > treq_internal.org_spend_cap_max_usd() then
    raise exception 'spend_cap_too_high';
  end if;
  insert into public.organization_cloud_settings
    (org_id, allow_managed, allow_byos, org_cap_usd, member_cap_usd, updated_at)
  values (p_org_id, coalesce(p_allow_managed, false), coalesce(p_allow_byos, false),
          round(p_org_cap_usd, 2), round(p_member_cap_usd, 2), now())
  on conflict (org_id) do update set
    allow_managed = excluded.allow_managed, allow_byos = excluded.allow_byos,
    org_cap_usd = excluded.org_cap_usd, member_cap_usd = excluded.member_cap_usd,
    updated_at = excluded.updated_at;
  return treq_internal.organization_cloud_settings_json(p_org_id);
end;
$$;

CREATE OR REPLACE FUNCTION "public"."set_placement_state"("p_placement_id" "uuid", "p_state" "text", "p_disk_gb" integer DEFAULT NULL::integer, "p_at" timestamp with time zone DEFAULT NULL::timestamp with time zone) RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_placement public.remote_instance_placements;
  v_price public.machine_type_prices;
  v_want text;
  v_now timestamptz := now();
  v_at timestamptz := least(coalesce(p_at, now()), now());
  v_start timestamptz;
begin
  perform treq_internal.require_service_role();
  -- Split first, so an interval closed below is priced correctly.
  perform treq_internal.split_repriced_intervals(v_now);

  update public.remote_instance_placements
     set state = p_state
   where id = p_placement_id
  returning * into v_placement;
  if not found then
    raise exception 'placement_not_found';
  end if;

  select greatest(v_at, coalesce(max(coalesce(u.ended_at, u.started_at)), v_at)) into v_at
    from public.usage_intervals u
   where u.placement_id = p_placement_id;

  select * into v_price
    from public.machine_type_prices
   where id = treq_internal.current_price_id(v_placement.machine_type_id, v_at);

  v_want := case
    when v_placement.role <> 'active' then null
    -- The machine bills until the provider confirms the delete.
    when p_state = 'deleting' then (
      select u.kind from public.usage_intervals u
       where u.placement_id = p_placement_id and u.ended_at is null
       order by u.started_at desc limit 1)
    when p_state in ('ready', 'waking', 'degraded', 'bootstrapping', 'installing_access', 'verifying')
      then 'running'
    when p_state = 'suspended' and treq_internal.billed_stopped_nanousd_per_gb_sec(v_price.machine_type_id, 'managed', v_price.stopped_nanousd_per_gb_sec) > 0
      then 'stopped_storage'
    else null
  end;

  update public.usage_intervals
     set ended_at = greatest(started_at, v_at)
   where placement_id = p_placement_id
     and ended_at is null
     and kind is distinct from v_want;

  if v_want is not null and not exists (
    select 1 from public.usage_intervals
     where placement_id = p_placement_id and ended_at is null and kind = v_want
  ) then
    select greatest(v_at, coalesce(max(u.ended_at), v_at)) into v_start
      from public.usage_intervals u
     where u.placement_id = p_placement_id;
    select * into v_price
      from public.machine_type_prices
     where id = treq_internal.current_price_id(v_placement.machine_type_id, v_start);
    if v_price.id is not null then
      insert into public.usage_intervals
        (placement_id, owner_user_id, kind, price_id, disk_gb, started_at, billing_mode)
      values
        (p_placement_id, v_placement.owner_user_id, v_want, v_price.id,
         case when v_want = 'stopped_storage' then coalesce(
           p_disk_gb,
           (select m.disk_gb from public.provider_machine_types m where m.id = v_placement.machine_type_id),
           0) end,
         v_start, v_placement.credential_source);
    end if;
  end if;

  -- A backdated start may span a price change.
  perform treq_internal.split_repriced_intervals(v_now);

  if v_placement.role = 'active' then
    update public.remote_instances
       set status = p_state,
           credential_source = v_placement.credential_source,
           credential_id = v_placement.credential_id,
           updated_at = v_now
     where id = v_placement.instance_id
       and (status is distinct from p_state
            or credential_source is distinct from v_placement.credential_source
            or credential_id is distinct from v_placement.credential_id);
  end if;
end;
$$;

CREATE OR REPLACE FUNCTION "public"."set_spend_cap"("p_cap_usd" numeric) RETURNS "jsonb"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_user uuid := (select auth.uid());
begin
  if v_user is null then
    raise exception 'not_authenticated' using errcode = '42501';
  end if;
  if p_cap_usd is null or p_cap_usd < 5 then
    raise exception 'spend_cap_too_low';
  end if;
  if p_cap_usd > treq_internal.spend_cap_max_usd() then
    raise exception 'spend_cap_too_high';
  end if;
  insert into public.spend_caps (user_id, cap_usd, updated_at)
  values (v_user, round(p_cap_usd, 2), now())
  on conflict (user_id) do update set cap_usd = excluded.cap_usd, updated_at = excluded.updated_at;
  return treq_internal.spend_status(v_user, now());
end;
$$;

CREATE OR REPLACE FUNCTION "public"."spend_cap_candidates"("p_now" timestamp with time zone) RETURNS TABLE("user_id" "uuid", "cap_usd" numeric, "spent_usd" numeric, "month_start" timestamp with time zone, "state" "text")
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  perform treq_internal.require_service_role();
  return query
  select o.owner_user_id,
         (st->>'cap_usd')::numeric, (st->>'spent_usd')::numeric,
         (st->>'month_start')::timestamptz, st->>'state'
    from (
      select distinct u.owner_user_id
        from public.usage_intervals u
       where coalesce(u.ended_at, p_now) >= least(date_trunc('month', p_now, 'UTC'), p_now - interval '32 days')
    ) o
   cross join lateral treq_internal.cloud_spend_status(o.owner_user_id, p_now) st
   where st->>'state' <> 'ok';
end;
$$;

CREATE OR REPLACE FUNCTION "public"."visible_installation_ids"() RETURNS bigint[]
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(array_agg(i.id), array[]::bigint[])
  from public.github_app_installations i
  where i.linked_user_id = (select auth.uid())
    or (i.organization_id is not null and public.is_organization_member(i.organization_id));
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."admin_config_validate"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
declare
  v_schema json := (select s.schema from treq_internal.admin_config_schemas s where s.key = new.key);
begin
  new.updated_at := now();
  if v_schema is not null and not extensions.jsonb_matches_schema(v_schema, new.value) then
    raise exception 'admin_config: % does not match its schema', new.key;
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."billed_nanousd"("p_cost" numeric, "p_markup_bps" integer, "p_billing_mode" "text") RETURNS numeric
    LANGUAGE "sql" STABLE
    SET "search_path" TO ''
    AS $$
  select case when p_billing_mode = 'byos'
              then p_cost * treq_internal.byos_markup_bps() / 10000.0
              else p_cost * (10000 + p_markup_bps) / 10000.0 end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."billed_running_nanousd_per_sec"("p_machine_type_id" "text", "p_billing_mode" "text", "p_fallback" numeric) RETURNS numeric
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (select (c.value #>> array['tiers', m.tier_id,
               case when p_billing_mode = 'byos' then 'byos_usd_per_hour' else 'managed_usd_per_hour' end])::numeric
            * 1e9 / 3600
       from public.provider_machine_types m, treq_internal.admin_config c
      where m.id = p_machine_type_id and c.key = 'list_prices'),
    p_fallback);
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."billed_stopped_nanousd_per_gb_sec"("p_machine_type_id" "text", "p_billing_mode" "text", "p_fallback" numeric) RETURNS numeric
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select case
    when (select (sp.capabilities->>'stopKeepsDisk')::boolean
            from public.provider_machine_types m
            join public.sandbox_providers sp on sp.kind = m.provider_kind
           where m.id = p_machine_type_id) is false then 0::numeric
    else coalesce(
      (select (c.value #>> array['stopped_disk',
                 case when p_billing_mode = 'byos' then 'byos_usd_per_gb_month' else 'managed_usd_per_gb_month' end])::numeric
              * 1e9 / (730 * 3600)
         from treq_internal.admin_config c
        where c.key = 'list_prices'),
      p_fallback)
  end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."byos_markup_bps"() RETURNS integer
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce((select (c.value #>> '{}')::int from treq_internal.admin_config c where c.key = 'byos_markup_bps'), 500);
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."capture_migration_fence"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if new.expected_fence is null then
    select fence into new.expected_fence from public.remote_instances where id = new.instance_id;
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."clear_remote_lapse_on_entitlement"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if new.owner_id is null then
    return null;
  end if;
  update public.remote_instances r
  set lapsed_at = null, updated_at = now()
  where r.lapsed_at is not null
    and r.status <> 'deleted'
    and (
      (new.owner_type = 'user' and r.owner_user_id = new.owner_id)
      or (
        new.owner_type = 'organization'
        and r.owner_user_id in (
          select m.user_id from public.organization_members m where m.org_id = new.owner_id
        )
      )
    )
    and treq_internal.instance_cloud_entitled(r.owner_user_id, r.billing_org_id);
  return null;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."cloud_access"("p_user_id" "uuid", "p_org_id" "uuid") RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select case
    when p_org_id is null then jsonb_build_object(
      'entitled', treq_internal.user_has_personal_pro(p_user_id),
      'allow_managed', treq_internal.user_has_personal_pro(p_user_id),
      'allow_byos', treq_internal.user_can_byos(p_user_id))
    else (
      select jsonb_build_object(
        'entitled', coalesce(e.ok and (s.allow_managed or s.allow_byos), false),
        'allow_managed', coalesce(e.ok and s.allow_managed, false),
        'allow_byos', coalesce(e.ok and s.allow_byos, false))
        from (select exists (
                       select 1 from public.organization_members m
                        where m.org_id = p_org_id and m.user_id = p_user_id)
                     and treq_internal.organization_has_team(p_org_id) as ok) e
        left join public.organization_cloud_settings s on s.org_id = p_org_id)
  end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."cloud_spend_status"("p_user_id" "uuid", "p_now" timestamp with time zone) RETURNS "jsonb"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_org uuid := treq_internal.user_billing_org(p_user_id);
  v_settings jsonb;
  v_member numeric;
  v_all numeric;
  v_member_cap numeric;
  v_org_cap numeric;
begin
  if v_org is null then
    return treq_internal.spend_status(p_user_id, p_now) || jsonb_build_object('scope', 'personal');
  end if;
  v_settings := treq_internal.organization_cloud_settings_json(v_org);
  v_member_cap := (v_settings->>'member_cap_usd')::numeric;
  v_org_cap := (v_settings->>'org_cap_usd')::numeric;
  v_member := round(treq_internal.org_spend_nanousd(v_org, p_user_id, p_now) / 1e9, 6);
  v_all := round(treq_internal.org_spend_nanousd(v_org, null, p_now) / 1e9, 6);
  return jsonb_build_object(
    'scope', 'organization',
    'org_id', v_org,
    'cap_usd', v_member_cap,
    'spent_usd', v_member,
    'org_cap_usd', v_org_cap,
    'org_spent_usd', v_all,
    'month_start', treq_internal.org_spend_window_start(v_org, p_now),
    'state', case when v_member >= v_member_cap or v_all >= v_org_cap then 'capped'
                  when v_member >= v_member_cap * 0.8 or v_all >= v_org_cap * 0.8 then 'warning'
                  else 'ok' end);
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."current_price_id"("p_machine_type_id" "text", "p_at" timestamp with time zone) RETURNS "uuid"
    LANGUAGE "sql" STABLE
    SET "search_path" TO ''
    AS $$
  select p.id
    from public.machine_type_prices p
   where p.machine_type_id = p_machine_type_id
     and p.effective_from <= p_at
     and (p.effective_to is null or p.effective_to > p_at)
   order by p.effective_from desc
   limit 1;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."instance_cloud_entitled"("p_user_id" "uuid", "p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select (treq_internal.cloud_access(p_user_id, p_org_id)->>'entitled')::boolean;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."month_spend_nanousd"("p_user_id" "uuid", "p_now" timestamp with time zone) RETURNS bigint
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  with bounds as (
    select treq_internal.spend_window_start(p_user_id, p_now) as month_start
  ),
  reported as (
    select coalesce(sum(r.billed_nanousd), 0) as billed,
           max(r.hour) + interval '1 hour' as reported_until
      from public.usage_reports r, bounds b
     where r.owner_user_id = p_user_id
       and r.billing_org_id is null
       and r.hour >= b.month_start and r.hour < p_now
  ),
  open as (
    select coalesce(sum(
             extract(epoch from
               least(coalesce(u.ended_at, p_now), p_now)
               - greatest(u.started_at, greatest(b.month_start, coalesce(rp.reported_until, b.month_start))))
             * case u.kind
                 when 'running' then treq_internal.billed_running_nanousd_per_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.running_nanousd_per_sec, p.markup_bps, u.billing_mode))
                 else treq_internal.billed_stopped_nanousd_per_gb_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.stopped_nanousd_per_gb_sec, p.markup_bps, u.billing_mode)) * coalesce(u.disk_gb, 0)
               end), 0) as billed
      from bounds b
     cross join reported rp
      join public.usage_intervals u
        on u.owner_user_id = p_user_id
       and u.billing_org_id is null
       and u.started_at < p_now
       and coalesce(u.ended_at, p_now) > greatest(b.month_start, coalesce(rp.reported_until, b.month_start))
      join public.machine_type_prices p on p.id = u.price_id
  )
  select (round((select billed from reported) + (select billed from open)))::bigint;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."org_spend_cap_max_usd"() RETURNS numeric
    LANGUAGE "sql" IMMUTABLE
    SET "search_path" TO ''
    AS $$
  select 10000::numeric;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."org_spend_nanousd"("p_org_id" "uuid", "p_user_id" "uuid", "p_now" timestamp with time zone) RETURNS bigint
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  with w as (select treq_internal.org_spend_window_start(p_org_id, p_now) as start)
  select coalesce(round(sum(
           extract(epoch from least(coalesce(u.ended_at, p_now), p_now) - greatest(u.started_at, w.start))
           * case u.kind
               when 'running' then treq_internal.billed_running_nanousd_per_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.running_nanousd_per_sec, p.markup_bps, u.billing_mode))
               else treq_internal.billed_stopped_nanousd_per_gb_sec(p.machine_type_id, u.billing_mode, treq_internal.billed_nanousd(p.stopped_nanousd_per_gb_sec, p.markup_bps, u.billing_mode)) * coalesce(u.disk_gb, 0)
             end)), 0)::bigint
    from w
    join public.usage_intervals u
      on u.billing_org_id = p_org_id
     and (p_user_id is null or u.owner_user_id = p_user_id)
     and u.started_at < p_now
     and coalesce(u.ended_at, p_now) > w.start
    join public.machine_type_prices p on p.id = u.price_id;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."org_spend_window_start"("p_org_id" "uuid", "p_now" timestamp with time zone) RETURNS timestamp with time zone
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (select date_trunc('hour', s.current_period_start + interval '1 hour' - interval '1 microsecond')
       from public.billing_subscriptions s
      where s.owner_type = 'organization' and s.owner_id = p_org_id
        and s.plan = 'team'
        and s.status in ('trialing', 'active', 'past_due')
        and s.current_period_start <= p_now
        and s.current_period_end > p_now
      order by s.current_period_start desc
      limit 1),
    date_trunc('month', p_now, 'UTC'));
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organization_cloud_settings_json"("p_org_id" "uuid") RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select jsonb_build_object(
    'org_id', p_org_id,
    'allow_managed', coalesce(s.allow_managed, false),
    'allow_byos', coalesce(s.allow_byos, false),
    'org_cap_usd', coalesce(s.org_cap_usd, 500),
    'member_cap_usd', coalesce(s.member_cap_usd, 50))
    from (select 1) _
    left join public.organization_cloud_settings s on s.org_id = p_org_id;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organization_drop_member"("p_org_id" "uuid", "p_user_id" "uuid", "p_successor" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_role text;
  v_successor uuid := p_successor;
begin
  perform 1 from public.organizations o where o.id = p_org_id for update;

  v_role := treq_internal.organization_role(p_org_id, p_user_id);
  if v_role is null then
    raise exception 'That account is not a member of this organization.'
      using errcode = 'PT404', hint = 'member_not_found';
  end if;
  if v_role = 'owner' and (
    select count(*) from public.organization_members m
    where m.org_id = p_org_id and m.role = 'owner'
  ) <= 1 then
    raise exception 'An organization needs at least one owner.'
      using errcode = 'PT409', hint = 'last_owner';
  end if;

  delete from public.organization_members m
  where m.org_id = p_org_id and m.user_id = p_user_id;

  if v_successor is null or v_successor = p_user_id then
    select m.user_id into v_successor
    from public.organization_members m
    where m.org_id = p_org_id and m.role = 'owner'
    order by m.created_at, m.user_id
    limit 1;
  end if;

  update public.github_app_installations i
  set linked_user_id = v_successor, updated_at = now()
  where i.organization_id = p_org_id
    and i.linked_user_id = p_user_id;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organization_has_team"("p_org_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1
    from public.billing_subscriptions s
    where s.owner_type = 'organization'
      and s.owner_id = p_org_id
      and s.plan = 'team'
      and treq_internal.subscription_entitles(s.status, s.current_period_end)
  );
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organization_role"("p_org_id" "uuid", "p_user_id" "uuid") RETURNS "text"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select m.role from public.organization_members m
  where m.org_id = p_org_id and m.user_id = p_user_id;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organization_seats_used"("p_org_id" "uuid") RETURNS integer
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select
    (select count(*) from public.organization_members m where m.org_id = p_org_id)::int
    + (select count(*) from public.organization_invites v
       where v.org_id = p_org_id
         and v.accepted_at is null
         and v.revoked_at is null
         and v.expires_at > now())::int;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."organizations_on_account_delete"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_org_id uuid;
  v_successor uuid;
begin
  for v_org_id in
    select m.org_id from public.organization_members m
    where m.user_id = old.id
    order by m.org_id
  loop
    perform 1 from public.organizations o where o.id = v_org_id for update;

    delete from public.organization_members m
    where m.org_id = v_org_id and m.user_id = old.id;

    select m.user_id into v_successor
    from public.organization_members m
    where m.org_id = v_org_id
    order by (m.role = 'owner') desc, m.created_at, m.user_id
    limit 1;

    if v_successor is null then
      update public.github_app_installations i
      set organization_id = null, updated_at = now()
      where i.organization_id = v_org_id;
      delete from public.organization_invites v where v.org_id = v_org_id;
      delete from public.organizations o where o.id = v_org_id;
    else
      update public.organization_members m
      set role = 'owner'
      where m.org_id = v_org_id and m.user_id = v_successor and m.role <> 'owner';

      update public.github_app_installations i
      set linked_user_id = v_successor, updated_at = now()
      where i.organization_id = v_org_id
        and i.linked_user_id = old.id;
    end if;
  end loop;
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."placement_billing_org"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if tg_op = 'INSERT' then
    new.billing_org_id := (select i.billing_org_id from public.remote_instances i where i.id = new.instance_id);
  elsif new.billing_org_id is distinct from old.billing_org_id then
    raise exception 'billing_org_immutable';
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."placements_byos_guard"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  -- On update a null credential is allowed: deleting a credential sets it
  -- null on dead placements (on delete set null).
  if tg_op = 'INSERT' and new.credential_source = 'byos' and new.credential_id is null then
    raise exception 'byos_credential_required';
  end if;
  if new.credential_source = 'byos' and new.credential_id is not null then
    -- Pairs with the row lock in delete_provider_credential().
    perform 1 from public.remote_provider_credentials c
      where c.id = new.credential_id
        and c.provider_kind = new.provider_kind
        and ((new.billing_org_id is null and c.owner_org_id is null and c.owner_user_id = new.owner_user_id)
             or (new.billing_org_id is not null and c.owner_org_id = new.billing_org_id))
      for key share;
    if not found then
      raise exception 'byos_credential_mismatch';
    end if;
  end if;
  if new.credential_source = 'managed' and exists (
    select 1 from public.remote_instance_placements p
     where p.instance_id = new.instance_id
       and p.role = 'active'
       and p.credential_source = 'byos'
  ) then
    raise exception 'byos_placement_must_stay_byos';
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."provider_credential_delete_vault"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from vault.secrets where id = old.vault_secret_id;
  return old;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."prune_user_config_versions"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  delete from public.user_config_snapshots
   where owner_user_id = new.owner_user_id
     and scope = new.scope
     and version <= new.version - 3;
  return null;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."record_trial_claim"() RETURNS "trigger"
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if new.owner_type = 'user' and new.trial_used_at is not null then
    insert into public.billing_trial_claims (email_key)
    select treq_internal.trial_email_key(u.email)
      from auth.users u
     where u.id = new.owner_id and u.email is not null
    on conflict (email_key) do nothing;
  end if;
  return null;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."remote_instance_disk_quota"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if new.machine_type_id is not null then
    select m.disk_gb into new.disk_quota_gb
      from public.provider_machine_types m
     where m.id = new.machine_type_id;
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."require_organization_manager"("p_org_id" "uuid", "p_actor" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if coalesce(treq_internal.organization_role(p_org_id, p_actor), '') not in ('owner', 'admin') then
    raise exception 'Only an owner or admin of this organization can do that.'
      using errcode = 'PT403', hint = 'admin_required';
  end if;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."require_organization_owner"("p_org_id" "uuid", "p_actor" "uuid") RETURNS "void"
    LANGUAGE "plpgsql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
begin
  if treq_internal.organization_role(p_org_id, p_actor) is distinct from 'owner' then
    raise exception 'Only an owner of this organization can do that.'
      using errcode = 'PT403', hint = 'owner_required';
  end if;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."require_service_role"() RETURNS "void"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if coalesce(current_setting('role', true), '') <> 'service_role'
     and current_user not in ('postgres', 'supabase_admin') then
    raise exception 'service role required' using errcode = '42501';
  end if;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."spend_cap_max_usd"() RETURNS numeric
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce((select (c.value #>> '{}')::numeric from treq_internal.admin_config c where c.key = 'spend_cap_max_usd'), 1000);
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."spend_status"("p_user_id" "uuid", "p_now" timestamp with time zone) RETURNS "jsonb"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  with s as (
    select coalesce((select c.cap_usd from public.spend_caps c where c.user_id = p_user_id), 50)::numeric as cap,
           round(treq_internal.month_spend_nanousd(p_user_id, p_now) / 1e9, 6) as spent
  )
  select jsonb_build_object(
    'cap_usd', s.cap,
    'spent_usd', s.spent,
    'month_start', treq_internal.spend_window_start(p_user_id, p_now),
    'state', case when s.spent >= s.cap then 'capped'
                  when s.spent >= s.cap * 0.8 then 'warning'
                  else 'ok' end)
    from s;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."spend_window_start"("p_user_id" "uuid", "p_now" timestamp with time zone) RETURNS timestamp with time zone
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select coalesce(
    (select date_trunc('hour', s.current_period_start + interval '1 hour' - interval '1 microsecond')
       from public.billing_subscriptions s
      where s.owner_type = 'user' and s.owner_id = p_user_id
        and s.plan = 'pro'
        and s.status in ('trialing', 'active', 'past_due')
        and s.current_period_start <= p_now
        and s.current_period_end > p_now
      order by s.current_period_start desc
      limit 1),
    date_trunc('month', p_now, 'UTC'));
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."split_repriced_intervals"("p_now" timestamp with time zone) RETURNS integer
    LANGUAGE "plpgsql" SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
declare
  v_id uuid;
  v_end timestamptz;
  v_machine_type text;
  v_next uuid;
  v_count int := 0;
begin
  loop
    select u.id, p.effective_to, p.machine_type_id
      into v_id, v_end, v_machine_type
      from public.usage_intervals u
      join public.machine_type_prices p on p.id = u.price_id
     where u.ended_at is null
       and p.effective_to is not null
       and p.effective_to <= p_now
       and u.started_at < p.effective_to
     order by u.started_at
     limit 1
     for update of u;
    exit when not found;

    v_next := treq_internal.current_price_id(v_machine_type, v_end);
    update public.usage_intervals set ended_at = v_end where id = v_id;
    if v_next is not null then
      insert into public.usage_intervals
        (placement_id, owner_user_id, kind, price_id, disk_gb, started_at, billing_mode)
      select u.placement_id, u.owner_user_id, u.kind, v_next, u.disk_gb, v_end, u.billing_mode
        from public.usage_intervals u
       where u.id = v_id;
    end if;
    v_count := v_count + 1;
  end loop;
  return v_count;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."subscription_entitles"("p_status" "text", "p_current_period_end" timestamp with time zone) RETURNS boolean
    LANGUAGE "sql" STABLE
    SET "search_path" TO ''
    AS $$
  select p_status in ('trialing', 'active', 'past_due')
    and (p_current_period_end is null
      or p_current_period_end > now() - interval '30 days');
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."trial_email_key"("p_email" "text") RETURNS "text"
    LANGUAGE "sql" IMMUTABLE
    SET "search_path" TO ''
    AS $$
  with parts as (
    select split_part(lower(trim(p_email)), '@', 1) as local,
           split_part(lower(trim(p_email)), '@', 2) as domain
  ),
  norm as (
    select case when domain in ('gmail.com', 'googlemail.com')
                then replace(split_part(local, '+', 1), '.', '')
                else split_part(local, '+', 1) end as local,
           case when domain = 'googlemail.com' then 'gmail.com' else domain end as domain
      from parts
  )
  select encode(sha256(convert_to(local || '@' || domain, 'UTF8')), 'hex') from norm;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."usage_interval_billing_org"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if tg_op = 'INSERT' then
    new.billing_org_id := (select p.billing_org_id from public.remote_instance_placements p where p.id = new.placement_id);
  elsif new.billing_org_id is distinct from old.billing_org_id then
    raise exception 'usage_intervals is append and close only';
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."usage_intervals_guard"() RETURNS "trigger"
    LANGUAGE "plpgsql"
    SET "search_path" TO ''
    AS $$
begin
  if new.started_at <> old.started_at
     or new.price_id <> old.price_id
     or new.owner_user_id <> old.owner_user_id
     or new.placement_id <> old.placement_id
     or new.kind <> old.kind
     or new.billing_mode <> old.billing_mode
     or (old.ended_at is not null and new.ended_at is distinct from old.ended_at) then
    raise exception 'usage_intervals is append and close only';
  end if;
  return new;
end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."user_billing_org"("p_user_id" "uuid") RETURNS "uuid"
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select case
    when exists (select 1 from public.remote_instances i
                  where i.owner_user_id = p_user_id and i.status <> 'deleted')
      then (select i.billing_org_id from public.remote_instances i
             where i.owner_user_id = p_user_id and i.status <> 'deleted'
             order by i.created_at desc limit 1)
    else (select p.org_id from public.user_cloud_profiles p
           where p.user_id = p_user_id
             and exists (select 1 from public.organization_members m
                          where m.org_id = p.org_id and m.user_id = p_user_id))
  end;
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."user_can_byos"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select treq_internal.user_has_personal_pro(p_user_id);
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."user_has_personal_pro"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1 from public.billing_subscriptions s
     where s.owner_type = 'user' and s.owner_id = p_user_id and s.plan = 'pro'
       and treq_internal.subscription_entitles(s.status, s.current_period_end));
$$;

CREATE OR REPLACE FUNCTION "treq_internal"."user_has_pro"("p_user_id" "uuid") RETURNS boolean
    LANGUAGE "sql" STABLE SECURITY DEFINER
    SET "search_path" TO ''
    AS $$
  select exists (
    select 1
    from public.billing_subscriptions s
    where s.owner_type = 'user'
      and s.owner_id = p_user_id
      and s.plan = 'pro'
      and treq_internal.subscription_entitles(s.status, s.current_period_end)
  )
  or exists (
    select 1
    from public.organization_members m
    where m.user_id = p_user_id
      and treq_internal.organization_has_team(m.org_id)
  );
$$;

CREATE FOREIGN DATA WRAPPER "stripe_wrapper" HANDLER "extensions"."stripe_fdw_handler" VALIDATOR "extensions"."stripe_fdw_validator";

CREATE SERVER "stripe_server" FOREIGN DATA WRAPPER "stripe_wrapper" OPTIONS (
    "api_key_name" 'stripe'
);

CREATE TABLE IF NOT EXISTS "public"."billing_customers" (
    "owner_type" "text" NOT NULL,
    "owner_id" "uuid" NOT NULL,
    "stripe_customer_id" "text" NOT NULL,
    "trial_used_at" timestamp with time zone,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "billing_customers_owner_type_check" CHECK (("owner_type" = ANY (ARRAY['user'::"text", 'organization'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."billing_events" (
    "stripe_event_id" "text" NOT NULL,
    "type" "text" NOT NULL,
    "received_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."billing_subscriptions" (
    "stripe_subscription_id" "text" NOT NULL,
    "stripe_customer_id" "text" NOT NULL,
    "owner_type" "text",
    "owner_id" "uuid",
    "plan" "text" NOT NULL,
    "status" "text" NOT NULL,
    "current_period_end" timestamp with time zone,
    "cancel_at_period_end" boolean DEFAULT false NOT NULL,
    "trial_end" timestamp with time zone,
    "stripe_event_created" timestamp with time zone NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "current_period_start" timestamp with time zone,
    CONSTRAINT "billing_subscriptions_check" CHECK ((("owner_type" IS NULL) = ("owner_id" IS NULL))),
    CONSTRAINT "billing_subscriptions_owner_type_check" CHECK (("owner_type" = ANY (ARRAY['user'::"text", 'organization'::"text"]))),
    CONSTRAINT "billing_subscriptions_plan_check" CHECK (("plan" = ANY (ARRAY['pro'::"text", 'team'::"text"]))),
    CONSTRAINT "billing_subscriptions_status_check" CHECK (("status" = ANY (ARRAY['incomplete'::"text", 'incomplete_expired'::"text", 'trialing'::"text", 'active'::"text", 'past_due'::"text", 'canceled'::"text", 'unpaid'::"text", 'paused'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."billing_trial_claims" (
    "email_key" "text" NOT NULL,
    "claimed_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."desktop_auth_tokens" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "user_id" "uuid" NOT NULL,
    "token" "text" NOT NULL,
    "used" boolean DEFAULT false,
    "expires_at" timestamp with time zone NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"()
);

CREATE TABLE IF NOT EXISTS "public"."github_app_installations" (
    "id" bigint NOT NULL,
    "account_login" "text" NOT NULL,
    "account_type" "text" NOT NULL,
    "account_avatar_url" "text",
    "app_id" integer NOT NULL,
    "linked_user_id" "uuid",
    "suspended_at" timestamp with time zone,
    "created_at" timestamp with time zone DEFAULT "now"(),
    "updated_at" timestamp with time zone DEFAULT "now"(),
    "organization_id" "uuid",
    CONSTRAINT "github_app_installations_account_type_check" CHECK (("account_type" = ANY (ARRAY['User'::"text", 'Organization'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."github_install_intents" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "user_id" "uuid" NOT NULL,
    "state_hash" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "expires_at" timestamp with time zone NOT NULL,
    "consumed_at" timestamp with time zone
);

CREATE TABLE IF NOT EXISTS "public"."github_repositories" (
    "id" bigint NOT NULL,
    "installation_id" bigint NOT NULL,
    "owner" "text" NOT NULL,
    "name" "text" NOT NULL,
    "full_name" "text" NOT NULL,
    "private" boolean DEFAULT false,
    "default_branch" "text" DEFAULT 'main'::"text",
    "created_at" timestamp with time zone DEFAULT "now"(),
    "updated_at" timestamp with time zone DEFAULT "now"()
);

CREATE TABLE IF NOT EXISTS "public"."github_user_tokens" (
    "user_id" "uuid" NOT NULL,
    "access_token_secret_id" "uuid" NOT NULL,
    "refresh_token_secret_id" "uuid",
    "expires_at" timestamp with time zone,
    "refresh_expires_at" timestamp with time zone,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."github_webhook_receipts" (
    "delivery_id" "text" NOT NULL,
    "event_name" "text" NOT NULL,
    "action" "text",
    "installation_id" bigint,
    "repository_id" bigint,
    "payload_hash" "text" NOT NULL,
    "received_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "accepted_at" timestamp with time zone,
    "command_ids" "uuid"[] DEFAULT '{}'::"uuid"[] NOT NULL,
    "processing_error" "text"
);

CREATE TABLE IF NOT EXISTS "public"."linear_oauth_intents" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "user_id" "uuid" NOT NULL,
    "state_hash" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "expires_at" timestamp with time zone NOT NULL,
    "consumed_at" timestamp with time zone
);

CREATE TABLE IF NOT EXISTS "public"."linear_oauth_tokens" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "user_id" "uuid" NOT NULL,
    "expires_at" timestamp with time zone,
    "linear_workspace_id" "text" NOT NULL,
    "linear_workspace_name" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "access_token_secret_id" "uuid" NOT NULL,
    "refresh_token_secret_id" "uuid"
);

CREATE TABLE IF NOT EXISTS "public"."machine_type_prices" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "machine_type_id" "text" NOT NULL,
    "running_nanousd_per_sec" bigint NOT NULL,
    "stopped_nanousd_per_gb_sec" bigint DEFAULT 0 NOT NULL,
    "markup_bps" integer DEFAULT 2000 NOT NULL,
    "effective_from" timestamp with time zone DEFAULT "now"() NOT NULL,
    "effective_to" timestamp with time zone,
    CONSTRAINT "machine_type_prices_markup_bps_check" CHECK (("markup_bps" >= 0)),
    CONSTRAINT "machine_type_prices_running_nanousd_per_sec_check" CHECK (("running_nanousd_per_sec" >= 0)),
    CONSTRAINT "machine_type_prices_stopped_nanousd_per_gb_sec_check" CHECK (("stopped_nanousd_per_gb_sec" >= 0))
);

CREATE TABLE IF NOT EXISTS "public"."organization_cloud_settings" (
    "org_id" "uuid" NOT NULL,
    "allow_managed" boolean DEFAULT false NOT NULL,
    "allow_byos" boolean DEFAULT false NOT NULL,
    "org_cap_usd" numeric(10,2) DEFAULT 500 NOT NULL,
    "member_cap_usd" numeric(10,2) DEFAULT 50 NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "organization_cloud_settings_member_cap_usd_check" CHECK (("member_cap_usd" >= (5)::numeric)),
    CONSTRAINT "organization_cloud_settings_org_cap_usd_check" CHECK (("org_cap_usd" >= (5)::numeric))
);

CREATE TABLE IF NOT EXISTS "public"."organization_invites" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "org_id" "uuid" NOT NULL,
    "email" "text" NOT NULL,
    "token_hash" "text" NOT NULL,
    "invited_by" "uuid",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "expires_at" timestamp with time zone NOT NULL,
    "accepted_at" timestamp with time zone,
    "accepted_by" "uuid",
    "revoked_at" timestamp with time zone,
    CONSTRAINT "organization_invites_email_check" CHECK ((("char_length"("email") >= 3) AND ("char_length"("email") <= 320)))
);

CREATE TABLE IF NOT EXISTS "public"."organization_members" (
    "org_id" "uuid" NOT NULL,
    "user_id" "uuid" NOT NULL,
    "role" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "organization_members_role_check" CHECK (("role" = ANY (ARRAY['owner'::"text", 'admin'::"text", 'member'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."organization_projects" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "org_id" "uuid",
    "name" "text" NOT NULL,
    "repos" "jsonb" DEFAULT '[]'::"jsonb" NOT NULL,
    "prompt" "text" DEFAULT ''::"text" NOT NULL,
    "context_paths" "jsonb" DEFAULT '[]'::"jsonb" NOT NULL,
    "created_by" "uuid" DEFAULT "auth"."uid"(),
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "owner_user_id" "uuid",
    CONSTRAINT "organization_projects_context_paths_check" CHECK (("jsonb_typeof"("context_paths") = 'array'::"text")),
    CONSTRAINT "organization_projects_name_check" CHECK ((("char_length"("name") BETWEEN 1 AND 100) AND ("name" = "btrim"("name")))),
    CONSTRAINT "organization_projects_one_owner" CHECK ((("org_id" IS NULL) <> ("owner_user_id" IS NULL))),
    CONSTRAINT "organization_projects_repos_check" CHECK ("public"."is_remote_repo_list"("repos"))
);

CREATE TABLE IF NOT EXISTS "public"."organizations" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "name" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "organizations_name_check" CHECK ((("char_length"("name") BETWEEN 1 AND 100) AND ("name" = "btrim"("name"))))
);

CREATE TABLE IF NOT EXISTS "public"."pro_provider_defaults" (
    "tier_id" "text" NOT NULL,
    "region" "text" NOT NULL,
    "machine_type_id" "text" NOT NULL,
    "computed_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."profiles" (
    "id" "uuid" NOT NULL,
    "email" "text",
    "full_name" "text",
    "avatar_url" "text",
    "created_at" timestamp with time zone DEFAULT "now"(),
    "updated_at" timestamp with time zone DEFAULT "now"(),
    "can_own_team" boolean DEFAULT false NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."provider_machine_types" (
    "id" "text" NOT NULL,
    "provider_kind" "text" NOT NULL,
    "vendor_type" "text" NOT NULL,
    "tier_id" "text" NOT NULL,
    "vcpu" numeric NOT NULL,
    "ram_gib" numeric NOT NULL,
    "disk_gb" integer NOT NULL,
    "regions" "text"[] NOT NULL,
    "selectable" boolean DEFAULT true NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."remote_audit_events" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid",
    "instance_id" "uuid",
    "endpoint_id" "uuid",
    "event_type" "text" NOT NULL,
    "detail" "jsonb" DEFAULT '{}'::"jsonb" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "correlation_id" "text",
    "provider_request_id" "text",
    "idempotency_key" "text",
    "duration_ms" integer,
    "severity" "text" DEFAULT 'info'::"text" NOT NULL,
    CONSTRAINT "remote_audit_events_severity_check" CHECK (("severity" = ANY (ARRAY['info'::"text", 'warning'::"text", 'error'::"text"])))
);

COMMENT ON COLUMN "public"."remote_audit_events"."correlation_id" IS 'Request-scoped id threaded through the desktop request, this Edge Function operation, the provider call, and (when echoed back) the SSH command that triggered it. See supabase/functions/_shared/remote/correlation.ts.';

COMMENT ON COLUMN "public"."remote_audit_events"."severity" IS 'Coarse severity so failure-inspection views can filter without pattern-matching event_type suffixes.';

CREATE TABLE IF NOT EXISTS "public"."remote_audit_retention_config" (
    "id" boolean DEFAULT true NOT NULL,
    "retention_days" integer DEFAULT 1 NOT NULL,
    "team_retention_days" integer DEFAULT 7 NOT NULL,
    CONSTRAINT "remote_audit_retention_config_id_check" CHECK ("id"),
    CONSTRAINT "remote_audit_retention_config_retention_days_check" CHECK (("retention_days" > 0)),
    CONSTRAINT "remote_audit_retention_config_team_retention_days_check" CHECK (("team_retention_days" > 0))
);

CREATE TABLE IF NOT EXISTS "public"."remote_client_keys" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "public_key" "text" NOT NULL,
    "fingerprint_sha256" "text" NOT NULL,
    "comment" "text",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "revoked_at" timestamp with time zone,
    "algorithm" "text" NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."remote_endpoint_authorized_keys" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "endpoint_id" "uuid" NOT NULL,
    "client_key_id" "uuid" NOT NULL,
    "installed_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "removed_at" timestamp with time zone
);

CREATE TABLE IF NOT EXISTS "public"."remote_endpoint_host_keys" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "endpoint_id" "uuid" NOT NULL,
    "algorithm" "text" NOT NULL,
    "fingerprint_sha256" "text" NOT NULL,
    "comment" "text",
    "generation" bigint DEFAULT 0 NOT NULL,
    "trusted_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "revoked_at" timestamp with time zone
);

CREATE TABLE IF NOT EXISTS "public"."remote_endpoints" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "instance_id" "uuid",
    "source" "text" NOT NULL,
    "display_name" "text" NOT NULL,
    "hostname" "text" NOT NULL,
    "port" integer DEFAULT 22 NOT NULL,
    "username" "text" NOT NULL,
    "alias" "text",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "remote_endpoints_check" CHECK ((("source" <> 'explicit_alias'::"text") OR ("alias" IS NOT NULL))),
    CONSTRAINT "remote_endpoints_port_check" CHECK ((("port" >= 1) AND ("port" <= 65535))),
    CONSTRAINT "remote_endpoints_source_check" CHECK (("source" = ANY (ARRAY['managed'::"text", 'user_managed'::"text", 'explicit_alias'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."remote_gateway_secrets" (
    "placement_id" "uuid" NOT NULL,
    "secret_id" "uuid" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."remote_instance_activity" (
    "instance_id" "uuid" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "placement_id" "uuid",
    "last_state" "text" NOT NULL,
    "probed_at" timestamp with time zone NOT NULL,
    "probe_ok" boolean,
    "probe_failures" integer DEFAULT 0 NOT NULL,
    "last_active_at" timestamp with time zone,
    "idle_timeout_min" integer NOT NULL,
    "stopped_at" timestamp with time zone,
    "summary" "jsonb",
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "remote_instance_activity_idle_timeout_min_check" CHECK (("idle_timeout_min" > 0)),
    CONSTRAINT "remote_instance_activity_last_state_check" CHECK (("last_state" = ANY (ARRAY['running'::"text", 'stopped'::"text"]))),
    CONSTRAINT "remote_instance_activity_probe_failures_check" CHECK (("probe_failures" >= 0))
);

CREATE TABLE IF NOT EXISTS "public"."remote_instances" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "provider_kind" "text" NOT NULL,
    "provider_resource_id" "text",
    "region" "text" NOT NULL,
    "size_preset" "text" NOT NULL,
    "status" "text" DEFAULT 'unprovisioned'::"text" NOT NULL,
    "generation" bigint DEFAULT 0 NOT NULL,
    "endpoint_id" "uuid",
    "image_manifest_version" integer DEFAULT 1 NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "ready_at" timestamp with time zone,
    "disk_quota_gb" integer DEFAULT 5 NOT NULL,
    "vcpu_quota" integer DEFAULT 1 NOT NULL,
    "ram_quota_gb" integer DEFAULT 2 NOT NULL,
    "lapsed_at" timestamp with time zone,
    "tier_id" "text",
    "machine_type_id" "text",
    "active_placement_id" "uuid",
    "fence" bigint DEFAULT 0 NOT NULL,
    "credential_source" "text" DEFAULT 'managed'::"text" NOT NULL,
    "credential_id" "uuid",
    "billing_org_id" "uuid",
    CONSTRAINT "remote_instances_credential_source_check" CHECK (("credential_source" = ANY (ARRAY['managed'::"text", 'byos'::"text"]))),
    CONSTRAINT "remote_instances_provider_kind_check" CHECK (("provider_kind" = ANY (ARRAY['boat'::"text", 'local'::"text", 'daytona'::"text", 'fly_machines'::"text", 'e2b'::"text", 'cloudflare'::"text"]))),
    CONSTRAINT "remote_instances_ram_quota_gb_check" CHECK (("ram_quota_gb" = 2)),
    CONSTRAINT "remote_instances_region_check" CHECK (("region" = ANY (ARRAY['us_east'::"text", 'us_west'::"text", 'eu_west'::"text", 'ap_southeast'::"text"]))),
    CONSTRAINT "remote_instances_size_preset_check" CHECK (("size_preset" = ANY (ARRAY['small'::"text", 'medium'::"text", 'large'::"text"]))),
    CONSTRAINT "remote_instances_status_check" CHECK (("status" = ANY (ARRAY['unprovisioned'::"text", 'provisioning'::"text", 'bootstrapping'::"text", 'installing_access'::"text", 'verifying'::"text", 'ready'::"text", 'suspended'::"text", 'waking'::"text", 'reprovisioning'::"text", 'degraded'::"text", 'failed'::"text", 'deleting'::"text", 'deleted'::"text"]))),
    CONSTRAINT "remote_instances_vcpu_quota_check" CHECK (("vcpu_quota" = 1))
);

COMMENT ON COLUMN "public"."remote_instances"."disk_quota_gb" IS 'Enforced base disk allocation in GB. Fixed at 5 in this delivery - add-on purchase is not yet implemented (prds/remote-development.md Non-goals).';

COMMENT ON COLUMN "public"."remote_instances"."vcpu_quota" IS 'Enforced base vCPU allocation. Fixed at 1 in this delivery.';

COMMENT ON COLUMN "public"."remote_instances"."ram_quota_gb" IS 'Enforced base RAM allocation in GB. Fixed at 2 in this delivery.';

COMMENT ON COLUMN "public"."remote_instances"."lapsed_at" IS 'When the owner''s Pro entitlement was found to have ended. Cleared when Pro returns. The lapse sweep deletes the instance 30 days after this.';

CREATE OR REPLACE VIEW "public"."remote_instance_health" AS
 SELECT "id" AS "instance_id",
    "owner_user_id",
    "status",
    "generation",
    "region",
    "size_preset",
    "ready_at",
    "updated_at",
    ( SELECT "count"(*) AS "count"
           FROM "public"."remote_audit_events" "e"
          WHERE (("e"."instance_id" = "i"."id") AND ("e"."severity" = 'error'::"text") AND ("e"."created_at" > ("now"() - '24:00:00'::interval)))) AS "failures_last_24h",
    ( SELECT "max"("e"."created_at") AS "max"
           FROM "public"."remote_audit_events" "e"
          WHERE (("e"."instance_id" = "i"."id") AND ("e"."severity" = 'error'::"text"))) AS "last_failure_at"
   FROM "public"."remote_instances" "i";

COMMENT ON VIEW "public"."remote_instance_health" IS 'One row per managed instance with a rolling failure count, for an at-a-glance operational dashboard without hand-rolling the join every time.';

CREATE TABLE IF NOT EXISTS "public"."remote_instance_operations" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "instance_id" "uuid",
    "operation_type" "text" NOT NULL,
    "status" "text" DEFAULT 'pending'::"text" NOT NULL,
    "idempotency_key" "text" NOT NULL,
    "provider_request_id" "text",
    "error_message" "text",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "finished_at" timestamp with time zone,
    CONSTRAINT "remote_instance_operations_operation_type_check" CHECK (("operation_type" = ANY (ARRAY['provision'::"text", 'wake'::"text", 'reprovision'::"text", 'delete'::"text", 'resize'::"text", 'register_client_key'::"text", 'revoke_client_key'::"text", 'issue_certificate'::"text", 'register_endpoint'::"text", 'register_repository'::"text", 'install_authorized_key'::"text", 'remove_authorized_key'::"text", 'keyscan_host_key'::"text", 'admin_revoke_client_key'::"text", 'admin_force_recover_instance'::"text"]))),
    CONSTRAINT "remote_instance_operations_status_check" CHECK (("status" = ANY (ARRAY['pending'::"text", 'in_progress'::"text", 'succeeded'::"text", 'failed'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."remote_integration_secrets" (
    "placement_id" "uuid" NOT NULL,
    "secret_id" "uuid" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."remote_process_pins" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "instance_id" "uuid" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "pid" integer,
    "command" "text",
    "pattern" "text",
    "expires_at" timestamp with time zone NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "remote_process_pins_check" CHECK ((("pid" IS NULL) <> ("pattern" IS NULL))),
    CONSTRAINT "remote_process_pins_pattern_check" CHECK ((("char_length"("pattern") >= 1) AND ("char_length"("pattern") <= 200))),
    CONSTRAINT "remote_process_pins_pid_check" CHECK (("pid" > 1))
);

CREATE TABLE IF NOT EXISTS "public"."remote_provider_credentials" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid",
    "provider_kind" "text" NOT NULL,
    "vault_secret_id" "uuid" NOT NULL,
    "label" "text",
    "validated_at" timestamp with time zone,
    "invalid_at" timestamp with time zone,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "owner_org_id" "uuid",
    CONSTRAINT "remote_provider_credentials_label_check" CHECK ((("label" IS NULL) OR ("char_length"("label") <= 80))),
    CONSTRAINT "remote_provider_credentials_one_owner" CHECK ((("owner_user_id" IS NULL) <> ("owner_org_id" IS NULL)))
);

CREATE OR REPLACE VIEW "public"."remote_recent_failures" AS
 SELECT "id",
    "owner_user_id",
    "instance_id",
    "endpoint_id",
    "event_type",
    "correlation_id",
    "provider_request_id",
    "idempotency_key",
    "duration_ms",
    ("detail" ->> 'stage'::"text") AS "readiness_stage",
    ("detail" ->> 'reason'::"text") AS "reason",
    ("detail" ->> 'error'::"text") AS "error_message",
    ("detail" ->> 'kind'::"text") AS "failure_kind",
    "created_at"
   FROM "public"."remote_audit_events"
  WHERE (("severity" = 'error'::"text") OR ("event_type" ~~ '%_failed'::"text"))
  ORDER BY "created_at" DESC;

COMMENT ON VIEW "public"."remote_recent_failures" IS 'Non-raw, queryable view of readiness-stage, provider, certificate, and host-key failures for operator inspection. See prds/remote-development.md "operational dashboards and failure inspection tooling".';

CREATE TABLE IF NOT EXISTS "public"."remote_repositories" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "endpoint_id" "uuid",
    "remote_path" "text" NOT NULL,
    "display_name" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "instance_id" "uuid",
    "remote_url" "text",
    CONSTRAINT "remote_repositories_transport_owner_check" CHECK (("num_nonnulls"("endpoint_id", "instance_id") = 1))
);

CREATE TABLE IF NOT EXISTS "public"."sandbox_migration_steps" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "migration_id" "uuid" NOT NULL,
    "from_state" "text" NOT NULL,
    "to_state" "text" NOT NULL,
    "detail" "jsonb",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."sandbox_migrations" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "instance_id" "uuid" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "source_placement_id" "uuid" NOT NULL,
    "target_placement_id" "uuid",
    "target_machine_type_id" "text" NOT NULL,
    "reason" "text" NOT NULL,
    "state" "text" DEFAULT 'requested'::"text" NOT NULL,
    "preflight" "jsonb",
    "acknowledged_data_loss" boolean DEFAULT false NOT NULL,
    "deadline" timestamp with time zone,
    "lease_owner" "text",
    "lease_expires_at" timestamp with time zone,
    "attempt" integer DEFAULT 0 NOT NULL,
    "requested_by" "uuid",
    "error" "jsonb",
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "expected_fence" bigint,
    CONSTRAINT "sandbox_migrations_reason_check" CHECK (("reason" = ANY (ARRAY['user_resize'::"text", 'drain'::"text", 'retire'::"text", 'cheaper_default'::"text", 'restart'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."sandbox_providers" (
    "kind" "text" NOT NULL,
    "display_name" "text" NOT NULL,
    "status" "text" DEFAULT 'active'::"text" NOT NULL,
    "billing_granularity_sec" integer NOT NULL,
    "capabilities" "jsonb" DEFAULT '{}'::"jsonb" NOT NULL,
    "health" "text" DEFAULT 'ok'::"text" NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "sandbox_providers_billing_granularity_sec_check" CHECK (("billing_granularity_sec" > 0)),
    CONSTRAINT "sandbox_providers_health_check" CHECK (("health" = ANY (ARRAY['ok'::"text", 'degraded'::"text", 'down'::"text"]))),
    CONSTRAINT "sandbox_providers_kind_check" CHECK (("kind" = ANY (ARRAY['boat'::"text", 'local'::"text", 'daytona'::"text", 'fly_machines'::"text", 'e2b'::"text", 'cloudflare'::"text"]))),
    CONSTRAINT "sandbox_providers_status_check" CHECK (("status" = ANY (ARRAY['active'::"text", 'draining'::"text", 'retiring'::"text", 'retired'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."size_tiers" (
    "id" "text" NOT NULL,
    "label" "text" NOT NULL,
    "vcpu" numeric NOT NULL,
    "ram_gib" numeric NOT NULL,
    "min_disk_gb" integer NOT NULL,
    "sort" integer NOT NULL,
    CONSTRAINT "size_tiers_min_disk_gb_check" CHECK (("min_disk_gb" > 0)),
    CONSTRAINT "size_tiers_ram_gib_check" CHECK (("ram_gib" > (0)::numeric)),
    CONSTRAINT "size_tiers_vcpu_check" CHECK (("vcpu" > (0)::numeric))
);

CREATE TABLE IF NOT EXISTS "public"."spend_caps" (
    "user_id" "uuid" NOT NULL,
    "cap_usd" numeric(10,2) DEFAULT 50 NOT NULL,
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "spend_caps_cap_usd_check" CHECK (("cap_usd" >= (5)::numeric))
);

CREATE OR REPLACE VIEW "public"."subscriptions" WITH ("security_invoker"='true') AS
 SELECT "plan",
    "status",
    "current_period_end"
   FROM "public"."get_current_user_subscription"() "get_current_user_subscription"("plan", "status", "current_period_end");

CREATE TABLE IF NOT EXISTS "public"."usage_intervals" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "placement_id" "uuid" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "kind" "text" NOT NULL,
    "price_id" "uuid" NOT NULL,
    "disk_gb" integer,
    "started_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "ended_at" timestamp with time zone,
    "billing_mode" "text" DEFAULT 'managed'::"text" NOT NULL,
    "billing_org_id" "uuid",
    CONSTRAINT "usage_intervals_billing_mode_check" CHECK (("billing_mode" = ANY (ARRAY['managed'::"text", 'byos'::"text"]))),
    CONSTRAINT "usage_intervals_check" CHECK ((("ended_at" IS NULL) OR ("ended_at" >= "started_at"))),
    CONSTRAINT "usage_intervals_kind_check" CHECK (("kind" = ANY (ARRAY['running'::"text", 'stopped_storage'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."usage_reports" (
    "identifier" "text" NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "hour" timestamp with time zone NOT NULL,
    "seconds" integer NOT NULL,
    "provider_cost_nanousd" bigint NOT NULL,
    "billed_nanousd" bigint NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "sent_at" timestamp with time zone,
    "stripe_status" "text",
    "error" "text",
    "byos_billed_nanousd" bigint DEFAULT 0 NOT NULL,
    "attempts" integer DEFAULT 0 NOT NULL,
    "billing_org_id" "uuid",
    CONSTRAINT "usage_reports_attempts_check" CHECK (("attempts" >= 0)),
    CONSTRAINT "usage_reports_stripe_status_check" CHECK (("stripe_status" = ANY (ARRAY['accepted'::"text", 'zero'::"text", 'error'::"text", 'no_customer'::"text", 'dead'::"text"])))
);

CREATE TABLE IF NOT EXISTS "public"."user_cloud_profiles" (
    "user_id" "uuid" NOT NULL,
    "org_id" "uuid",
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "public"."user_config_snapshots" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "owner_user_id" "uuid" NOT NULL,
    "scope" "text" NOT NULL,
    "version" bigint NOT NULL,
    "files" "jsonb" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    CONSTRAINT "user_config_snapshots_files_check" CHECK (("octet_length"(("files")::"text") <= 1048576)),
    CONSTRAINT "user_config_snapshots_scope_check" CHECK ((("scope" = 'app'::"text") OR ("scope" ~~ 'repo:%'::"text"))),
    CONSTRAINT "user_config_snapshots_version_check" CHECK (("version" > 0))
);

CREATE TABLE IF NOT EXISTS "public"."user_notifications" (
    "id" "uuid" DEFAULT "gen_random_uuid"() NOT NULL,
    "user_id" "uuid" NOT NULL,
    "kind" "text" NOT NULL,
    "period" "text" NOT NULL,
    "title" "text" NOT NULL,
    "body" "text" NOT NULL,
    "created_at" timestamp with time zone DEFAULT "now"() NOT NULL,
    "dismissed_at" timestamp with time zone
);

CREATE TABLE IF NOT EXISTS "treq_internal"."admin_config" (
    "key" "text" NOT NULL,
    "value" "jsonb" NOT NULL,
    "description" "text",
    "updated_at" timestamp with time zone DEFAULT "now"() NOT NULL
);

CREATE TABLE IF NOT EXISTS "treq_internal"."admin_config_schemas" (
    "key" "text" NOT NULL,
    "schema" json NOT NULL,
    CONSTRAINT "admin_config_schemas_schema_check" CHECK ("extensions"."json_matches_schema"('{"type":"object"}'::json, "schema"))
);

CREATE FOREIGN TABLE "treq_internal"."stripe_customers" (
    "id" "text",
    "email" "text",
    "name" "text",
    "description" "text",
    "created" timestamp without time zone,
    "attrs" "jsonb"
)
SERVER "stripe_server"
OPTIONS (
    "object" 'customers',
    "rowid_column" 'id'
);

CREATE FOREIGN TABLE "treq_internal"."stripe_subscriptions" (
    "id" "text",
    "customer" "text",
    "currency" "text",
    "current_period_start" timestamp without time zone,
    "current_period_end" timestamp without time zone,
    "attrs" "jsonb"
)
SERVER "stripe_server"
OPTIONS (
    "object" 'subscriptions',
    "rowid_column" 'id'
);

ALTER TABLE ONLY "public"."billing_customers"
    ADD CONSTRAINT "billing_customers_pkey" PRIMARY KEY ("owner_type", "owner_id");

ALTER TABLE ONLY "public"."billing_customers"
    ADD CONSTRAINT "billing_customers_stripe_customer_id_key" UNIQUE ("stripe_customer_id");

ALTER TABLE ONLY "public"."billing_events"
    ADD CONSTRAINT "billing_events_pkey" PRIMARY KEY ("stripe_event_id");

ALTER TABLE ONLY "public"."billing_subscriptions"
    ADD CONSTRAINT "billing_subscriptions_pkey" PRIMARY KEY ("stripe_subscription_id");

ALTER TABLE ONLY "public"."billing_trial_claims"
    ADD CONSTRAINT "billing_trial_claims_pkey" PRIMARY KEY ("email_key");

ALTER TABLE ONLY "public"."desktop_auth_tokens"
    ADD CONSTRAINT "desktop_auth_tokens_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."desktop_auth_tokens"
    ADD CONSTRAINT "desktop_auth_tokens_token_key" UNIQUE ("token");

ALTER TABLE ONLY "public"."github_app_installations"
    ADD CONSTRAINT "github_app_installations_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."github_install_intents"
    ADD CONSTRAINT "github_install_intents_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."github_install_intents"
    ADD CONSTRAINT "github_install_intents_state_hash_key" UNIQUE ("state_hash");

ALTER TABLE ONLY "public"."github_repositories"
    ADD CONSTRAINT "github_repositories_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."github_user_tokens"
    ADD CONSTRAINT "github_user_tokens_pkey" PRIMARY KEY ("user_id");

ALTER TABLE ONLY "public"."github_webhook_receipts"
    ADD CONSTRAINT "github_webhook_receipts_pkey" PRIMARY KEY ("delivery_id");

ALTER TABLE ONLY "public"."linear_oauth_intents"
    ADD CONSTRAINT "linear_oauth_intents_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."linear_oauth_intents"
    ADD CONSTRAINT "linear_oauth_intents_state_hash_key" UNIQUE ("state_hash");

ALTER TABLE ONLY "public"."linear_oauth_tokens"
    ADD CONSTRAINT "linear_oauth_tokens_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."linear_oauth_tokens"
    ADD CONSTRAINT "linear_oauth_tokens_user_id_key" UNIQUE ("user_id");

ALTER TABLE ONLY "public"."machine_type_prices"
    ADD CONSTRAINT "machine_type_prices_machine_type_id_tstzrange_excl" EXCLUDE USING "gist" ("machine_type_id" WITH =, "tstzrange"("effective_from", "effective_to") WITH &&);

ALTER TABLE ONLY "public"."machine_type_prices"
    ADD CONSTRAINT "machine_type_prices_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."organization_cloud_settings"
    ADD CONSTRAINT "organization_cloud_settings_pkey" PRIMARY KEY ("org_id");

ALTER TABLE ONLY "public"."organization_invites"
    ADD CONSTRAINT "organization_invites_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."organization_invites"
    ADD CONSTRAINT "organization_invites_token_hash_key" UNIQUE ("token_hash");

ALTER TABLE ONLY "public"."organization_members"
    ADD CONSTRAINT "organization_members_pkey" PRIMARY KEY ("org_id", "user_id");

ALTER TABLE ONLY "public"."organization_projects"
    ADD CONSTRAINT "organization_projects_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."organizations"
    ADD CONSTRAINT "organizations_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."pro_provider_defaults"
    ADD CONSTRAINT "pro_provider_defaults_pkey" PRIMARY KEY ("tier_id", "region");

ALTER TABLE ONLY "public"."profiles"
    ADD CONSTRAINT "profiles_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."provider_machine_types"
    ADD CONSTRAINT "provider_machine_types_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_audit_events"
    ADD CONSTRAINT "remote_audit_events_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_audit_retention_config"
    ADD CONSTRAINT "remote_audit_retention_config_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_client_keys"
    ADD CONSTRAINT "remote_client_keys_owner_user_id_fingerprint_sha256_key" UNIQUE ("owner_user_id", "fingerprint_sha256");

ALTER TABLE ONLY "public"."remote_client_keys"
    ADD CONSTRAINT "remote_client_keys_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_endpoint_authorized_keys"
    ADD CONSTRAINT "remote_endpoint_authorized_keys_endpoint_id_client_key_id_key" UNIQUE ("endpoint_id", "client_key_id");

ALTER TABLE ONLY "public"."remote_endpoint_authorized_keys"
    ADD CONSTRAINT "remote_endpoint_authorized_keys_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_endpoint_host_keys"
    ADD CONSTRAINT "remote_endpoint_host_keys_endpoint_id_fingerprint_sha256_key" UNIQUE ("endpoint_id", "fingerprint_sha256");

ALTER TABLE ONLY "public"."remote_endpoint_host_keys"
    ADD CONSTRAINT "remote_endpoint_host_keys_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_endpoints"
    ADD CONSTRAINT "remote_endpoints_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_gateway_secrets"
    ADD CONSTRAINT "remote_gateway_secrets_pkey" PRIMARY KEY ("placement_id");

ALTER TABLE ONLY "public"."remote_instance_activity"
    ADD CONSTRAINT "remote_instance_activity_pkey" PRIMARY KEY ("instance_id");

ALTER TABLE ONLY "public"."remote_instance_operations"
    ADD CONSTRAINT "remote_instance_operations_owner_user_id_idempotency_key_key" UNIQUE ("owner_user_id", "idempotency_key");

ALTER TABLE ONLY "public"."remote_instance_operations"
    ADD CONSTRAINT "remote_instance_operations_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_integration_secrets"
    ADD CONSTRAINT "remote_integration_secrets_pkey" PRIMARY KEY ("placement_id");

ALTER TABLE ONLY "public"."remote_process_pins"
    ADD CONSTRAINT "remote_process_pins_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_provider_credentials"
    ADD CONSTRAINT "remote_provider_credentials_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."remote_repositories"
    ADD CONSTRAINT "remote_repositories_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."sandbox_migration_steps"
    ADD CONSTRAINT "sandbox_migration_steps_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."sandbox_providers"
    ADD CONSTRAINT "sandbox_providers_pkey" PRIMARY KEY ("kind");

ALTER TABLE ONLY "public"."size_tiers"
    ADD CONSTRAINT "size_tiers_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."size_tiers"
    ADD CONSTRAINT "size_tiers_sort_key" UNIQUE ("sort");

ALTER TABLE ONLY "public"."spend_caps"
    ADD CONSTRAINT "spend_caps_pkey" PRIMARY KEY ("user_id");

ALTER TABLE ONLY "public"."usage_intervals"
    ADD CONSTRAINT "usage_intervals_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."usage_intervals"
    ADD CONSTRAINT "usage_intervals_placement_id_kind_tstzrange_excl" EXCLUDE USING "gist" ("placement_id" WITH =, "kind" WITH =, "tstzrange"("started_at", "ended_at") WITH &&);

ALTER TABLE ONLY "public"."usage_reports"
    ADD CONSTRAINT "usage_reports_pkey" PRIMARY KEY ("identifier");

ALTER TABLE ONLY "public"."user_cloud_profiles"
    ADD CONSTRAINT "user_cloud_profiles_pkey" PRIMARY KEY ("user_id");

ALTER TABLE ONLY "public"."user_config_snapshots"
    ADD CONSTRAINT "user_config_snapshots_owner_user_id_scope_version_key" UNIQUE ("owner_user_id", "scope", "version");

ALTER TABLE ONLY "public"."user_config_snapshots"
    ADD CONSTRAINT "user_config_snapshots_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."user_notifications"
    ADD CONSTRAINT "user_notifications_pkey" PRIMARY KEY ("id");

ALTER TABLE ONLY "public"."user_notifications"
    ADD CONSTRAINT "user_notifications_user_id_kind_period_key" UNIQUE ("user_id", "kind", "period");

ALTER TABLE ONLY "treq_internal"."admin_config"
    ADD CONSTRAINT "admin_config_pkey" PRIMARY KEY ("key");

ALTER TABLE ONLY "treq_internal"."admin_config_schemas"
    ADD CONSTRAINT "admin_config_schemas_pkey" PRIMARY KEY ("key");

CREATE INDEX "idx_billing_subscriptions_customer" ON "public"."billing_subscriptions" USING "btree" ("stripe_customer_id");

CREATE INDEX "idx_billing_subscriptions_owner" ON "public"."billing_subscriptions" USING "btree" ("owner_type", "owner_id");

CREATE INDEX "idx_desktop_auth_tokens_expires" ON "public"."desktop_auth_tokens" USING "btree" ("expires_at");

CREATE INDEX "idx_desktop_auth_tokens_token" ON "public"."desktop_auth_tokens" USING "btree" ("token");

CREATE INDEX "idx_gh_installations_linked_user" ON "public"."github_app_installations" USING "btree" ("linked_user_id");

CREATE INDEX "idx_gh_repos_full_name" ON "public"."github_repositories" USING "btree" ("full_name");

CREATE INDEX "idx_gh_repos_installation" ON "public"."github_repositories" USING "btree" ("installation_id");

CREATE INDEX "idx_github_app_installations_org" ON "public"."github_app_installations" USING "btree" ("organization_id");

CREATE INDEX "idx_install_intents_user" ON "public"."github_install_intents" USING "btree" ("user_id", "created_at");

CREATE INDEX "idx_linear_intents_user" ON "public"."linear_oauth_intents" USING "btree" ("user_id", "created_at");

CREATE INDEX "idx_organization_invites_org" ON "public"."organization_invites" USING "btree" ("org_id") WHERE (("accepted_at" IS NULL) AND ("revoked_at" IS NULL));

CREATE INDEX "idx_organization_members_user" ON "public"."organization_members" USING "btree" ("user_id");

CREATE INDEX "idx_organization_projects_org" ON "public"."organization_projects" USING "btree" ("org_id");

CREATE INDEX "idx_organization_projects_owner" ON "public"."organization_projects" USING "btree" ("owner_user_id");

CREATE INDEX "idx_webhook_receipts_received_at" ON "public"."github_webhook_receipts" USING "btree" ("received_at");

CREATE INDEX "remote_audit_events_correlation_id_idx" ON "public"."remote_audit_events" USING "btree" ("correlation_id") WHERE ("correlation_id" IS NOT NULL);

CREATE INDEX "remote_audit_events_owner_created_idx" ON "public"."remote_audit_events" USING "btree" ("owner_user_id", "created_at" DESC);

CREATE INDEX "remote_endpoint_authorized_keys_endpoint_idx" ON "public"."remote_endpoint_authorized_keys" USING "btree" ("endpoint_id");

CREATE INDEX "remote_endpoint_authorized_keys_owner_user_id_idx" ON "public"."remote_endpoint_authorized_keys" USING "btree" ("owner_user_id");

CREATE INDEX "remote_endpoint_host_keys_owner_user_id_idx" ON "public"."remote_endpoint_host_keys" USING "btree" ("owner_user_id");

CREATE INDEX "remote_endpoints_owner_user_id_idx" ON "public"."remote_endpoints" USING "btree" ("owner_user_id");

CREATE INDEX "remote_instance_activity_owner_user_id_idx" ON "public"."remote_instance_activity" USING "btree" ("owner_user_id");

CREATE INDEX "remote_instance_operations_instance_id_idx" ON "public"."remote_instance_operations" USING "btree" ("instance_id");

CREATE UNIQUE INDEX "remote_instance_placements_one_active" ON "public"."remote_instance_placements" USING "btree" ("instance_id") WHERE ("role" = 'active'::"text");

CREATE UNIQUE INDEX "remote_instance_placements_one_candidate" ON "public"."remote_instance_placements" USING "btree" ("instance_id") WHERE ("role" = 'candidate'::"text");

CREATE INDEX "remote_instance_placements_owner_user_id_idx" ON "public"."remote_instance_placements" USING "btree" ("owner_user_id");

CREATE INDEX "remote_instances_billing_org_id_idx" ON "public"."remote_instances" USING "btree" ("billing_org_id") WHERE ("billing_org_id" IS NOT NULL);

CREATE UNIQUE INDEX "remote_instances_one_live_per_owner" ON "public"."remote_instances" USING "btree" ("owner_user_id") WHERE ("status" <> 'deleted'::"text");

CREATE INDEX "remote_process_pins_instance" ON "public"."remote_process_pins" USING "btree" ("instance_id", "expires_at");

CREATE INDEX "remote_process_pins_owner_user_id_idx" ON "public"."remote_process_pins" USING "btree" ("owner_user_id");

CREATE UNIQUE INDEX "remote_provider_credentials_org_kind" ON "public"."remote_provider_credentials" USING "btree" ("owner_org_id", "provider_kind") WHERE ("owner_org_id" IS NOT NULL);

CREATE UNIQUE INDEX "remote_provider_credentials_personal_kind" ON "public"."remote_provider_credentials" USING "btree" ("owner_user_id", "provider_kind") WHERE ("owner_org_id" IS NULL);

CREATE UNIQUE INDEX "remote_repositories_endpoint_path_key" ON "public"."remote_repositories" USING "btree" ("endpoint_id", "remote_path") WHERE ("endpoint_id" IS NOT NULL);

CREATE UNIQUE INDEX "remote_repositories_instance_path_key" ON "public"."remote_repositories" USING "btree" ("instance_id", "remote_path") WHERE ("instance_id" IS NOT NULL);

CREATE INDEX "remote_repositories_owner_user_id_idx" ON "public"."remote_repositories" USING "btree" ("owner_user_id");

CREATE UNIQUE INDEX "sandbox_migrations_one_open" ON "public"."sandbox_migrations" USING "btree" ("instance_id") WHERE ("state" <> ALL (ARRAY['completed'::"text", 'rolled_back'::"text", 'failed'::"text", 'cancelled'::"text"]));

CREATE INDEX "usage_intervals_billing_org_time" ON "public"."usage_intervals" USING "btree" ("billing_org_id", "started_at") WHERE ("billing_org_id" IS NOT NULL);

CREATE INDEX "usage_intervals_open" ON "public"."usage_intervals" USING "btree" ("placement_id") WHERE ("ended_at" IS NULL);

CREATE INDEX "usage_intervals_owner_time" ON "public"."usage_intervals" USING "btree" ("owner_user_id", "started_at");

CREATE INDEX "usage_reports_unsent" ON "public"."usage_reports" USING "btree" ("created_at") WHERE (("sent_at" IS NULL) AND (("stripe_status" IS NULL) OR ("stripe_status" = 'error'::"text")));

CREATE OR REPLACE TRIGGER "billing_customers_record_trial_claim" AFTER INSERT OR UPDATE OF "trial_used_at" ON "public"."billing_customers" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."record_trial_claim"();

CREATE OR REPLACE TRIGGER "billing_subscriptions_clear_remote_lapse" AFTER INSERT OR UPDATE ON "public"."billing_subscriptions" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."clear_remote_lapse_on_entitlement"();

CREATE OR REPLACE TRIGGER "github_user_tokens_delete_secrets" AFTER DELETE ON "public"."github_user_tokens" FOR EACH ROW EXECUTE FUNCTION "public"."github_user_tokens_delete_secrets"();

CREATE OR REPLACE TRIGGER "linear_oauth_tokens_delete_secrets" AFTER DELETE ON "public"."linear_oauth_tokens" FOR EACH ROW EXECUTE FUNCTION "public"."linear_tokens_delete_secrets"();

CREATE OR REPLACE TRIGGER "remote_endpoint_authorized_keys_same_owner" BEFORE INSERT OR UPDATE OF "owner_user_id", "endpoint_id", "client_key_id" ON "public"."remote_endpoint_authorized_keys" FOR EACH ROW EXECUTE FUNCTION "public"."remote_enforce_same_owner"('endpoint_id', 'public.remote_endpoints', 'client_key_id', 'public.remote_client_keys');

CREATE OR REPLACE TRIGGER "remote_endpoint_host_keys_same_owner" BEFORE INSERT OR UPDATE OF "owner_user_id", "endpoint_id" ON "public"."remote_endpoint_host_keys" FOR EACH ROW EXECUTE FUNCTION "public"."remote_enforce_same_owner"('endpoint_id', 'public.remote_endpoints');

CREATE OR REPLACE TRIGGER "remote_endpoints_same_owner" BEFORE INSERT OR UPDATE OF "owner_user_id", "instance_id" ON "public"."remote_endpoints" FOR EACH ROW EXECUTE FUNCTION "public"."remote_enforce_same_owner"('instance_id', 'public.remote_instances');

CREATE OR REPLACE TRIGGER "remote_gateway_secrets_delete_vault" AFTER DELETE ON "public"."remote_gateway_secrets" FOR EACH ROW EXECUTE FUNCTION "public"."gateway_secret_delete_vault"();

CREATE OR REPLACE TRIGGER "remote_instance_placements_billing_org" BEFORE INSERT OR UPDATE OF "billing_org_id" ON "public"."remote_instance_placements" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."placement_billing_org"();

CREATE OR REPLACE TRIGGER "remote_instance_placements_byos_guard" BEFORE INSERT OR UPDATE OF "credential_source", "credential_id", "owner_user_id", "provider_kind" ON "public"."remote_instance_placements" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."placements_byos_guard"();

CREATE OR REPLACE TRIGGER "remote_instances_disk_quota" BEFORE INSERT OR UPDATE OF "machine_type_id" ON "public"."remote_instances" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."remote_instance_disk_quota"();

CREATE OR REPLACE TRIGGER "remote_instances_same_owner" BEFORE INSERT OR UPDATE OF "owner_user_id", "endpoint_id" ON "public"."remote_instances" FOR EACH ROW EXECUTE FUNCTION "public"."remote_enforce_same_owner"('endpoint_id', 'public.remote_endpoints');

CREATE OR REPLACE TRIGGER "remote_integration_secrets_delete_vault" AFTER DELETE ON "public"."remote_integration_secrets" FOR EACH ROW EXECUTE FUNCTION "public"."integration_secret_delete_vault"();

CREATE OR REPLACE TRIGGER "remote_provider_credentials_delete_vault" AFTER DELETE ON "public"."remote_provider_credentials" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."provider_credential_delete_vault"();

CREATE OR REPLACE TRIGGER "remote_repositories_same_owner" BEFORE INSERT OR UPDATE OF "owner_user_id", "endpoint_id", "instance_id" ON "public"."remote_repositories" FOR EACH ROW EXECUTE FUNCTION "public"."remote_enforce_same_owner"('endpoint_id', 'public.remote_endpoints', 'instance_id', 'public.remote_instances');

CREATE OR REPLACE TRIGGER "sandbox_migrations_capture_fence" BEFORE INSERT ON "public"."sandbox_migrations" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."capture_migration_fence"();

CREATE OR REPLACE TRIGGER "usage_intervals_billing_org" BEFORE INSERT OR UPDATE OF "billing_org_id" ON "public"."usage_intervals" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."usage_interval_billing_org"();

CREATE OR REPLACE TRIGGER "usage_intervals_guard" BEFORE UPDATE ON "public"."usage_intervals" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."usage_intervals_guard"();

CREATE OR REPLACE TRIGGER "user_config_snapshots_keep_3_versions" AFTER INSERT ON "public"."user_config_snapshots" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."prune_user_config_versions"();

CREATE OR REPLACE TRIGGER "admin_config_validate" BEFORE INSERT OR UPDATE ON "treq_internal"."admin_config" FOR EACH ROW EXECUTE FUNCTION "treq_internal"."admin_config_validate"();

ALTER TABLE ONLY "public"."desktop_auth_tokens"
    ADD CONSTRAINT "desktop_auth_tokens_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."github_app_installations"
    ADD CONSTRAINT "github_app_installations_linked_user_id_fkey" FOREIGN KEY ("linked_user_id") REFERENCES "auth"."users"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."github_app_installations"
    ADD CONSTRAINT "github_app_installations_organization_id_fkey" FOREIGN KEY ("organization_id") REFERENCES "public"."organizations"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."github_install_intents"
    ADD CONSTRAINT "github_install_intents_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."github_repositories"
    ADD CONSTRAINT "github_repositories_installation_id_fkey" FOREIGN KEY ("installation_id") REFERENCES "public"."github_app_installations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."github_user_tokens"
    ADD CONSTRAINT "github_user_tokens_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."linear_oauth_intents"
    ADD CONSTRAINT "linear_oauth_intents_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."linear_oauth_tokens"
    ADD CONSTRAINT "linear_oauth_tokens_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."machine_type_prices"
    ADD CONSTRAINT "machine_type_prices_machine_type_id_fkey" FOREIGN KEY ("machine_type_id") REFERENCES "public"."provider_machine_types"("id");

ALTER TABLE ONLY "public"."organization_cloud_settings"
    ADD CONSTRAINT "organization_cloud_settings_org_id_fkey" FOREIGN KEY ("org_id") REFERENCES "public"."organizations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."organization_invites"
    ADD CONSTRAINT "organization_invites_accepted_by_fkey" FOREIGN KEY ("accepted_by") REFERENCES "auth"."users"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."organization_invites"
    ADD CONSTRAINT "organization_invites_invited_by_fkey" FOREIGN KEY ("invited_by") REFERENCES "auth"."users"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."organization_invites"
    ADD CONSTRAINT "organization_invites_org_id_fkey" FOREIGN KEY ("org_id") REFERENCES "public"."organizations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."organization_members"
    ADD CONSTRAINT "organization_members_org_id_fkey" FOREIGN KEY ("org_id") REFERENCES "public"."organizations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."organization_members"
    ADD CONSTRAINT "organization_members_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."organization_projects"
    ADD CONSTRAINT "organization_projects_created_by_fkey" FOREIGN KEY ("created_by") REFERENCES "auth"."users"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."organization_projects"
    ADD CONSTRAINT "organization_projects_org_id_fkey" FOREIGN KEY ("org_id") REFERENCES "public"."organizations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."organization_projects"
    ADD CONSTRAINT "organization_projects_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."pro_provider_defaults"
    ADD CONSTRAINT "pro_provider_defaults_machine_type_id_fkey" FOREIGN KEY ("machine_type_id") REFERENCES "public"."provider_machine_types"("id");

ALTER TABLE ONLY "public"."pro_provider_defaults"
    ADD CONSTRAINT "pro_provider_defaults_tier_id_fkey" FOREIGN KEY ("tier_id") REFERENCES "public"."size_tiers"("id");

ALTER TABLE ONLY "public"."profiles"
    ADD CONSTRAINT "profiles_id_fkey" FOREIGN KEY ("id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."provider_machine_types"
    ADD CONSTRAINT "provider_machine_types_provider_kind_fkey" FOREIGN KEY ("provider_kind") REFERENCES "public"."sandbox_providers"("kind");

ALTER TABLE ONLY "public"."provider_machine_types"
    ADD CONSTRAINT "provider_machine_types_tier_id_fkey" FOREIGN KEY ("tier_id") REFERENCES "public"."size_tiers"("id");

ALTER TABLE ONLY "public"."remote_audit_events"
    ADD CONSTRAINT "remote_audit_events_endpoint_id_fkey" FOREIGN KEY ("endpoint_id") REFERENCES "public"."remote_endpoints"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_audit_events"
    ADD CONSTRAINT "remote_audit_events_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_audit_events"
    ADD CONSTRAINT "remote_audit_events_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_client_keys"
    ADD CONSTRAINT "remote_client_keys_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoint_authorized_keys"
    ADD CONSTRAINT "remote_endpoint_authorized_keys_client_key_id_fkey" FOREIGN KEY ("client_key_id") REFERENCES "public"."remote_client_keys"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoint_authorized_keys"
    ADD CONSTRAINT "remote_endpoint_authorized_keys_endpoint_id_fkey" FOREIGN KEY ("endpoint_id") REFERENCES "public"."remote_endpoints"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoint_authorized_keys"
    ADD CONSTRAINT "remote_endpoint_authorized_keys_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoint_host_keys"
    ADD CONSTRAINT "remote_endpoint_host_keys_endpoint_id_fkey" FOREIGN KEY ("endpoint_id") REFERENCES "public"."remote_endpoints"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoint_host_keys"
    ADD CONSTRAINT "remote_endpoint_host_keys_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoints"
    ADD CONSTRAINT "remote_endpoints_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_endpoints"
    ADD CONSTRAINT "remote_endpoints_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_gateway_secrets"
    ADD CONSTRAINT "remote_gateway_secrets_placement_id_fkey" FOREIGN KEY ("placement_id") REFERENCES "public"."remote_instance_placements"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_activity"
    ADD CONSTRAINT "remote_instance_activity_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_activity"
    ADD CONSTRAINT "remote_instance_activity_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_activity"
    ADD CONSTRAINT "remote_instance_activity_placement_id_fkey" FOREIGN KEY ("placement_id") REFERENCES "public"."remote_instance_placements"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_instance_operations"
    ADD CONSTRAINT "remote_instance_operations_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_instance_operations"
    ADD CONSTRAINT "remote_instance_operations_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_credential_id_fkey" FOREIGN KEY ("credential_id") REFERENCES "public"."remote_provider_credentials"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_machine_type_id_fkey" FOREIGN KEY ("machine_type_id") REFERENCES "public"."provider_machine_types"("id");

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instance_placements"
    ADD CONSTRAINT "remote_instance_placements_provider_kind_fkey" FOREIGN KEY ("provider_kind") REFERENCES "public"."sandbox_providers"("kind");

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_active_placement_fkey" FOREIGN KEY ("active_placement_id") REFERENCES "public"."remote_instance_placements"("id") ON DELETE SET NULL DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_credential_id_fkey" FOREIGN KEY ("credential_id") REFERENCES "public"."remote_provider_credentials"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_endpoint_id_fkey" FOREIGN KEY ("endpoint_id") REFERENCES "public"."remote_endpoints"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_machine_type_id_fkey" FOREIGN KEY ("machine_type_id") REFERENCES "public"."provider_machine_types"("id");

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_instances"
    ADD CONSTRAINT "remote_instances_tier_id_fkey" FOREIGN KEY ("tier_id") REFERENCES "public"."size_tiers"("id");

ALTER TABLE ONLY "public"."remote_integration_secrets"
    ADD CONSTRAINT "remote_integration_secrets_placement_id_fkey" FOREIGN KEY ("placement_id") REFERENCES "public"."remote_instance_placements"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_process_pins"
    ADD CONSTRAINT "remote_process_pins_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_process_pins"
    ADD CONSTRAINT "remote_process_pins_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_provider_credentials"
    ADD CONSTRAINT "remote_provider_credentials_owner_org_id_fkey" FOREIGN KEY ("owner_org_id") REFERENCES "public"."organizations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_provider_credentials"
    ADD CONSTRAINT "remote_provider_credentials_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_provider_credentials"
    ADD CONSTRAINT "remote_provider_credentials_provider_kind_fkey" FOREIGN KEY ("provider_kind") REFERENCES "public"."sandbox_providers"("kind");

ALTER TABLE ONLY "public"."remote_repositories"
    ADD CONSTRAINT "remote_repositories_endpoint_id_fkey" FOREIGN KEY ("endpoint_id") REFERENCES "public"."remote_endpoints"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_repositories"
    ADD CONSTRAINT "remote_repositories_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."remote_repositories"
    ADD CONSTRAINT "remote_repositories_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."sandbox_migration_steps"
    ADD CONSTRAINT "sandbox_migration_steps_migration_id_fkey" FOREIGN KEY ("migration_id") REFERENCES "public"."sandbox_migrations"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_instance_id_fkey" FOREIGN KEY ("instance_id") REFERENCES "public"."remote_instances"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_source_placement_id_fkey" FOREIGN KEY ("source_placement_id") REFERENCES "public"."remote_instance_placements"("id");

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_target_machine_type_id_fkey" FOREIGN KEY ("target_machine_type_id") REFERENCES "public"."provider_machine_types"("id");

ALTER TABLE ONLY "public"."sandbox_migrations"
    ADD CONSTRAINT "sandbox_migrations_target_placement_id_fkey" FOREIGN KEY ("target_placement_id") REFERENCES "public"."remote_instance_placements"("id");

ALTER TABLE ONLY "public"."spend_caps"
    ADD CONSTRAINT "spend_caps_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."usage_intervals"
    ADD CONSTRAINT "usage_intervals_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."usage_intervals"
    ADD CONSTRAINT "usage_intervals_placement_id_fkey" FOREIGN KEY ("placement_id") REFERENCES "public"."remote_instance_placements"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."usage_intervals"
    ADD CONSTRAINT "usage_intervals_price_id_fkey" FOREIGN KEY ("price_id") REFERENCES "public"."machine_type_prices"("id");

ALTER TABLE ONLY "public"."usage_reports"
    ADD CONSTRAINT "usage_reports_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."user_cloud_profiles"
    ADD CONSTRAINT "user_cloud_profiles_org_id_fkey" FOREIGN KEY ("org_id") REFERENCES "public"."organizations"("id") ON DELETE SET NULL;

ALTER TABLE ONLY "public"."user_cloud_profiles"
    ADD CONSTRAINT "user_cloud_profiles_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."user_config_snapshots"
    ADD CONSTRAINT "user_config_snapshots_owner_user_id_fkey" FOREIGN KEY ("owner_user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

ALTER TABLE ONLY "public"."user_notifications"
    ADD CONSTRAINT "user_notifications_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "auth"."users"("id") ON DELETE CASCADE;

CREATE POLICY "Anyone signed in can read size tiers" ON "public"."size_tiers" FOR SELECT TO "authenticated" USING (true);

CREATE POLICY "Members can view the profiles of their organization's members" ON "public"."profiles" FOR SELECT TO "authenticated" USING ((EXISTS ( SELECT 1
   FROM ("public"."organization_members" "mine"
     JOIN "public"."organization_members" "theirs" ON (("theirs"."org_id" = "mine"."org_id")))
  WHERE (("mine"."user_id" = ( SELECT "auth"."uid"() AS "uid")) AND ("theirs"."user_id" = "profiles"."id")))));

CREATE POLICY "Members can view their organization's installations" ON "public"."github_app_installations" FOR SELECT TO "authenticated" USING ((("organization_id" IS NOT NULL) AND "public"."is_organization_member"("organization_id")));

CREATE POLICY "Members can view their organization's members" ON "public"."organization_members" FOR SELECT TO "authenticated" USING ("public"."is_organization_member"("org_id"));

CREATE POLICY "Members can view their organization's subscriptions" ON "public"."billing_subscriptions" FOR SELECT TO "authenticated" USING ((("owner_type" = 'organization'::"text") AND "public"."is_organization_member"("owner_id")));

CREATE POLICY "Members can view their organizations" ON "public"."organizations" FOR SELECT TO "authenticated" USING ("public"."is_organization_member"("id"));

CREATE POLICY "Owners and admins can view their organization's billing custome" ON "public"."billing_customers" FOR SELECT TO "authenticated" USING ((("owner_type" = 'organization'::"text") AND "public"."can_manage_organization_billing"("owner_id")));

CREATE POLICY "Owners and admins can view their organization's invites" ON "public"."organization_invites" FOR SELECT TO "authenticated" USING ("public"."can_manage_organization_billing"("org_id"));

CREATE POLICY "Users can create own tokens" ON "public"."desktop_auth_tokens" FOR INSERT WITH CHECK ((( SELECT "auth"."uid"() AS "uid") = "user_id"));

CREATE POLICY "Users can update own profile" ON "public"."profiles" FOR UPDATE USING ((( SELECT "auth"."uid"() AS "uid") = "id"));

CREATE POLICY "Users can view own audit events" ON "public"."remote_audit_events" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own authorized key installs" ON "public"."remote_endpoint_authorized_keys" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own billing customer" ON "public"."billing_customers" FOR SELECT TO "authenticated" USING ((("owner_type" = 'user'::"text") AND ("owner_id" = ( SELECT "auth"."uid"() AS "uid"))));

CREATE POLICY "Users can view own billing subscriptions" ON "public"."billing_subscriptions" FOR SELECT TO "authenticated" USING ((("owner_type" = 'user'::"text") AND ("owner_id" = ( SELECT "auth"."uid"() AS "uid"))));

CREATE POLICY "Users can view own client keys" ON "public"."remote_client_keys" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own endpoint host keys" ON "public"."remote_endpoint_host_keys" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own endpoints" ON "public"."remote_endpoints" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own installations" ON "public"."github_app_installations" FOR SELECT USING (("linked_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own instance operations" ON "public"."remote_instance_operations" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own managed instance" ON "public"."remote_instances" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own profile" ON "public"."profiles" FOR SELECT USING ((( SELECT "auth"."uid"() AS "uid") = "id"));

CREATE POLICY "Users can view own remote repositories" ON "public"."remote_repositories" FOR SELECT USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

CREATE POLICY "Users can view own tokens" ON "public"."desktop_auth_tokens" FOR SELECT USING (((( SELECT "auth"."uid"() AS "uid") = "user_id") AND ("used" = false) AND ("expires_at" > "now"())));

CREATE POLICY "Users can view repos of visible installations" ON "public"."github_repositories" FOR SELECT TO "authenticated" USING (("installation_id" = ANY (( SELECT "public"."visible_installation_ids"() AS "visible_installation_ids")::bigint[])));

ALTER TABLE "public"."billing_customers" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."billing_events" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."billing_subscriptions" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."billing_trial_claims" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."desktop_auth_tokens" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."github_app_installations" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."github_install_intents" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."github_repositories" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."github_user_tokens" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."github_webhook_receipts" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."linear_oauth_intents" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."linear_oauth_tokens" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."machine_type_prices" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."organization_cloud_settings" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."organization_invites" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."organization_members" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."organization_projects" ENABLE ROW LEVEL SECURITY;

CREATE POLICY "organization_projects_member_all" ON "public"."organization_projects" TO "authenticated" USING ("public"."is_organization_member"("org_id")) WITH CHECK ("public"."is_organization_member"("org_id"));

CREATE POLICY "organization_projects_owner_all" ON "public"."organization_projects" TO "authenticated" USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid"))) WITH CHECK (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

ALTER TABLE "public"."organizations" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."pro_provider_defaults" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."profiles" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."provider_machine_types" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_audit_events" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_audit_retention_config" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_client_keys" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_endpoint_authorized_keys" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_endpoint_host_keys" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_endpoints" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_gateway_secrets" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_instance_activity" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_instance_operations" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_instance_placements" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_instances" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_integration_secrets" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_process_pins" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."remote_provider_credentials" ENABLE ROW LEVEL SECURITY;

CREATE POLICY "remote_provider_credentials_owner_read" ON "public"."remote_provider_credentials" FOR SELECT TO "authenticated" USING (("owner_user_id" = ( SELECT "auth"."uid"() AS "uid")));

ALTER TABLE "public"."remote_repositories" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."sandbox_migration_steps" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."sandbox_migrations" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."sandbox_providers" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."size_tiers" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."spend_caps" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."usage_intervals" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."usage_reports" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."user_cloud_profiles" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."user_config_snapshots" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "public"."user_notifications" ENABLE ROW LEVEL SECURITY;

CREATE POLICY "user_notifications_owner_read" ON "public"."user_notifications" FOR SELECT TO "authenticated" USING (("user_id" = ( SELECT "auth"."uid"() AS "uid")));

ALTER TABLE "treq_internal"."admin_config" ENABLE ROW LEVEL SECURITY;

ALTER TABLE "treq_internal"."admin_config_schemas" ENABLE ROW LEVEL SECURITY;

GRANT USAGE ON SCHEMA "public" TO "postgres";
GRANT USAGE ON SCHEMA "public" TO "anon";
GRANT USAGE ON SCHEMA "public" TO "authenticated";
GRANT USAGE ON SCHEMA "public" TO "service_role";

REVOKE ALL ON FUNCTION "public"."admin_config_get"("p_key" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."admin_config_get"("p_key" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."admin_config_set"("p_key" "text", "p_value" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."admin_config_set"("p_key" "text", "p_value" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."advance_migration"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."advance_migration"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."advance_migration_leased"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb", "p_owner" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."advance_migration_leased"("p_migration_id" "uuid", "p_expected_state" "text", "p_next_state" "text", "p_detail" "jsonb", "p_owner" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_attach_customer"("p_owner_type" "text", "p_owner_id" "uuid", "p_customer_id" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_attach_customer"("p_owner_type" "text", "p_owner_id" "uuid", "p_customer_id" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_record_checkout_completed"("p_event_id" "text", "p_customer_id" "text", "p_owner_type" "text", "p_owner_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_record_checkout_completed"("p_event_id" "text", "p_customer_id" "text", "p_owner_type" "text", "p_owner_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_record_subscription_event"("p_event_id" "text", "p_event_type" "text", "p_event_created" timestamp with time zone, "p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_current_period_start" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_record_subscription_event"("p_event_id" "text", "p_event_type" "text", "p_event_created" timestamp with time zone, "p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_current_period_start" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_record_subscription_snapshot"("p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_fetched_at" timestamp with time zone, "p_current_period_start" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_record_subscription_snapshot"("p_subscription_id" "text", "p_customer_id" "text", "p_plan" "text", "p_status" "text", "p_current_period_end" timestamp with time zone, "p_cancel_at_period_end" boolean, "p_trial_end" timestamp with time zone, "p_fetched_at" timestamp with time zone, "p_current_period_start" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_stale_subscriptions"("p_limit" integer) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_stale_subscriptions"("p_limit" integer) TO "service_role";

REVOKE ALL ON FUNCTION "public"."billing_trial_claimed"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."billing_trial_claimed"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."build_final_usage_reports"("p_user_id" "uuid", "p_until" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."build_final_usage_reports"("p_user_id" "uuid", "p_until" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."build_usage_reports"("p_until" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."build_usage_reports"("p_until" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."can_byos"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."can_byos"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."can_manage_organization_billing"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."can_manage_organization_billing"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."can_manage_organization_billing"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."cancel_open_migration"("p_instance_id" "uuid", "p_detail" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."cancel_open_migration"("p_instance_id" "uuid", "p_detail" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."claim_sandbox_migrations"("p_owner" "text", "p_lease_sec" integer, "p_limit" integer, "p_migration_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."claim_sandbox_migrations"("p_owner" "text", "p_lease_sec" integer, "p_limit" integer, "p_migration_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."cloud_context_for"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."cloud_context_for"("p_user_id" "uuid") TO "service_role";

GRANT ALL ON FUNCTION "public"."create_desktop_token"() TO "anon";
GRANT ALL ON FUNCTION "public"."create_desktop_token"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."create_desktop_token"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."cutover_migration"("p_migration_id" "uuid", "p_target_placement_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."cutover_migration"("p_migration_id" "uuid", "p_target_placement_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."cutover_placement"("p_instance_id" "uuid", "p_target_placement_id" "uuid", "p_expected_fence" bigint) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."cutover_placement"("p_instance_id" "uuid", "p_target_placement_id" "uuid", "p_expected_fence" bigint) TO "service_role";

REVOKE ALL ON FUNCTION "public"."delete_org_provider_credential"("p_org_id" "uuid", "p_kind" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."delete_org_provider_credential"("p_org_id" "uuid", "p_kind" "text") TO "authenticated";
GRANT ALL ON FUNCTION "public"."delete_org_provider_credential"("p_org_id" "uuid", "p_kind" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."delete_provider_credential"("p_kind" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."delete_provider_credential"("p_kind" "text") TO "authenticated";
GRANT ALL ON FUNCTION "public"."delete_provider_credential"("p_kind" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."dismiss_notification"("p_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."dismiss_notification"("p_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."dismiss_notification"("p_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."expire_clone_failure_parks"("p_limit" integer) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."expire_clone_failure_parks"("p_limit" integer) TO "service_role";

REVOKE ALL ON FUNCTION "public"."gateway_secret_delete_vault"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."gateway_secret_delete_vault"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."gateway_secret_load"("p_placement_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."gateway_secret_load"("p_placement_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."gateway_secret_save"("p_placement_id" "uuid", "p_secret" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."gateway_secret_save"("p_placement_id" "uuid", "p_secret" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_byos_catalog"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_byos_catalog"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_byos_catalog"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_cloud_profile"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_cloud_profile"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_cloud_profile"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_current_user_subscription"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_current_user_subscription"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_current_user_subscription"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_machine_catalog"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_machine_catalog"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_machine_catalog"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_organization_cloud_settings"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_organization_cloud_settings"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_organization_cloud_settings"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_spend_status"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_spend_status"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_spend_status"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_spend_status_for"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_spend_status_for"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_usage_summary"("p_from" timestamp with time zone, "p_to" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_usage_summary"("p_from" timestamp with time zone, "p_to" timestamp with time zone) TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_usage_summary"("p_from" timestamp with time zone, "p_to" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_user_config"("p_scope" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_user_config"("p_scope" "text") TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_user_config"("p_scope" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."get_workspace_activity"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."get_workspace_activity"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."get_workspace_activity"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."github_link_installation"("p_actor" "uuid", "p_installation_id" bigint, "p_account_login" "text", "p_account_type" "text", "p_account_avatar_url" "text", "p_app_id" integer) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."github_link_installation"("p_actor" "uuid", "p_installation_id" bigint, "p_account_login" "text", "p_account_type" "text", "p_account_avatar_url" "text", "p_app_id" integer) TO "service_role";

REVOKE ALL ON FUNCTION "public"."github_user_tokens_delete_secrets"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."github_user_tokens_delete_secrets"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."github_user_tokens_load"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."github_user_tokens_load"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."github_user_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_refresh_expires_at" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."github_user_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_refresh_expires_at" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."gtm_metrics"("p_from" "date", "p_to" "date") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."gtm_metrics"("p_from" "date", "p_to" "date") TO "service_role";

GRANT ALL ON FUNCTION "public"."handle_new_user"() TO "anon";
GRANT ALL ON FUNCTION "public"."handle_new_user"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."handle_new_user"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."has_cloud"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."has_cloud"("p_user_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."has_cloud"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."has_pro"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."has_pro"("p_user_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."has_pro"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."installation_has_pro"("p_installation_id" bigint) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."installation_has_pro"("p_installation_id" bigint) TO "service_role";

REVOKE ALL ON FUNCTION "public"."integration_secret_delete_vault"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."integration_secret_delete_vault"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."integration_secret_load"("p_placement_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."integration_secret_load"("p_placement_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."integration_secret_save"("p_placement_id" "uuid", "p_secret" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."integration_secret_save"("p_placement_id" "uuid", "p_secret" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."invoke_remote_admin"("p_action" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."invoke_remote_admin"("p_action" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."is_organization_member"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."is_organization_member"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."is_organization_member"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."is_organization_owner"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."is_organization_owner"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."is_organization_owner"("p_org_id" "uuid") TO "service_role";

GRANT ALL ON FUNCTION "public"."is_remote_repo_list"("p_repos" "jsonb") TO "anon";
GRANT ALL ON FUNCTION "public"."is_remote_repo_list"("p_repos" "jsonb") TO "authenticated";
GRANT ALL ON FUNCTION "public"."is_remote_repo_list"("p_repos" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."linear_tokens_delete_secrets"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."linear_tokens_delete_secrets"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."linear_tokens_load"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."linear_tokens_load"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."linear_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_workspace_id" "text", "p_workspace_name" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."linear_tokens_save"("p_user_id" "uuid", "p_access_token" "text", "p_refresh_token" "text", "p_expires_at" timestamp with time zone, "p_workspace_id" "text", "p_workspace_name" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."list_my_cloud_organizations"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."list_my_cloud_organizations"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."list_my_cloud_organizations"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."list_notifications"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."list_notifications"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."list_notifications"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."list_org_provider_credentials"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."list_org_provider_credentials"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."list_org_provider_credentials"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."list_provider_credentials"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."list_provider_credentials"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."list_provider_credentials"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."list_user_config_scopes"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."list_user_config_scopes"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."list_user_config_scopes"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_accept_invite"("p_actor" "uuid", "p_token" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_accept_invite"("p_actor" "uuid", "p_token" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_attach_installation"("p_actor" "uuid", "p_org_id" "uuid", "p_installation_id" bigint) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_attach_installation"("p_actor" "uuid", "p_org_id" "uuid", "p_installation_id" bigint) TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_create"("p_actor" "uuid", "p_name" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_create"("p_actor" "uuid", "p_name" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_delete"("p_actor" "uuid", "p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_delete"("p_actor" "uuid", "p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_demote_owner"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_demote_owner"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_has_team"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_has_team"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_invite"("p_actor" "uuid", "p_org_id" "uuid", "p_email" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_invite"("p_actor" "uuid", "p_org_id" "uuid", "p_email" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_leave"("p_actor" "uuid", "p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_leave"("p_actor" "uuid", "p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_promote_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_promote_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_remove_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_remove_member"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_revoke_invite"("p_actor" "uuid", "p_invite_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_revoke_invite"("p_actor" "uuid", "p_invite_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."organization_set_role"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid", "p_role" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."organization_set_role"("p_actor" "uuid", "p_org_id" "uuid", "p_user_id" "uuid", "p_role" "text") TO "service_role";

GRANT ALL ON TABLE "public"."remote_instance_placements" TO "service_role";

REVOKE ALL ON FUNCTION "public"."orphaned_placements"("p_limit" integer) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."orphaned_placements"("p_limit" integer) TO "service_role";

REVOKE ALL ON FUNCTION "public"."provider_credential_load_for_placement"("p_placement_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."provider_credential_load_for_placement"("p_placement_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."provider_credential_mark_invalid"("p_credential_id" "uuid", "p_key" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."provider_credential_mark_invalid"("p_credential_id" "uuid", "p_key" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."provider_credential_save"("p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."provider_credential_save"("p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."provider_credential_save_org"("p_org_id" "uuid", "p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."provider_credential_save_org"("p_org_id" "uuid", "p_user_id" "uuid", "p_kind" "text", "p_key" "text", "p_label" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."prune_expired_organization_invites"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."prune_expired_organization_invites"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."prune_remote_audit_events"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."prune_remote_audit_events"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."put_organization_project"("p_id" "uuid", "p_org_id" "uuid", "p_name" "text", "p_repos" "jsonb", "p_prompt" "text", "p_context_paths" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."put_organization_project"("p_id" "uuid", "p_org_id" "uuid", "p_name" "text", "p_repos" "jsonb", "p_prompt" "text", "p_context_paths" "jsonb") TO "authenticated";
GRANT ALL ON FUNCTION "public"."put_organization_project"("p_id" "uuid", "p_org_id" "uuid", "p_name" "text", "p_repos" "jsonb", "p_prompt" "text", "p_context_paths" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."put_user_config"("p_scope" "text", "p_expected_version" bigint, "p_files" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."put_user_config"("p_scope" "text", "p_expected_version" bigint, "p_files" "jsonb") TO "authenticated";
GRANT ALL ON FUNCTION "public"."put_user_config"("p_scope" "text", "p_expected_version" bigint, "p_files" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."recompute_pro_defaults"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."recompute_pro_defaults"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."record_user_notification"("p_user_id" "uuid", "p_kind" "text", "p_period" "text", "p_title" "text", "p_body" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."record_user_notification"("p_user_id" "uuid", "p_kind" "text", "p_period" "text", "p_title" "text", "p_body" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."release_sandbox_migration"("p_migration_id" "uuid", "p_owner" "text") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."release_sandbox_migration"("p_migration_id" "uuid", "p_owner" "text") TO "service_role";

REVOKE ALL ON FUNCTION "public"."remote_claim_lapsed_deletion"("p_instance_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."remote_claim_lapsed_deletion"("p_instance_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."remote_enforce_same_owner"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."remote_enforce_same_owner"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."remote_idle_candidates"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."remote_idle_candidates"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."remote_lapse_candidates"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."remote_lapse_candidates"() TO "service_role";

REVOKE ALL ON FUNCTION "public"."remote_sync_instance_lapse"("p_instance_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."remote_sync_instance_lapse"("p_instance_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."renew_sandbox_migration_lease"("p_migration_id" "uuid", "p_owner" "text", "p_lease_sec" integer) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."renew_sandbox_migration_lease"("p_migration_id" "uuid", "p_owner" "text", "p_lease_sec" integer) TO "service_role";

REVOKE ALL ON FUNCTION "public"."reverse_cutover"("p_instance_id" "uuid", "p_migration_id" "uuid", "p_detail" "jsonb") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."reverse_cutover"("p_instance_id" "uuid", "p_migration_id" "uuid", "p_detail" "jsonb") TO "service_role";

REVOKE ALL ON FUNCTION "public"."rollback_user_resizes"("p_user_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."rollback_user_resizes"("p_user_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."set_cloud_profile"("p_org_id" "uuid") FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."set_cloud_profile"("p_org_id" "uuid") TO "authenticated";
GRANT ALL ON FUNCTION "public"."set_cloud_profile"("p_org_id" "uuid") TO "service_role";

REVOKE ALL ON FUNCTION "public"."set_machine_type_price"("p_machine_type_id" "text", "p_running_nanousd_per_sec" bigint, "p_stopped_nanousd_per_gb_sec" bigint, "p_effective_from" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."set_machine_type_price"("p_machine_type_id" "text", "p_running_nanousd_per_sec" bigint, "p_stopped_nanousd_per_gb_sec" bigint, "p_effective_from" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."set_organization_cloud_settings"("p_org_id" "uuid", "p_allow_managed" boolean, "p_allow_byos" boolean, "p_org_cap_usd" numeric, "p_member_cap_usd" numeric) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."set_organization_cloud_settings"("p_org_id" "uuid", "p_allow_managed" boolean, "p_allow_byos" boolean, "p_org_cap_usd" numeric, "p_member_cap_usd" numeric) TO "authenticated";
GRANT ALL ON FUNCTION "public"."set_organization_cloud_settings"("p_org_id" "uuid", "p_allow_managed" boolean, "p_allow_byos" boolean, "p_org_cap_usd" numeric, "p_member_cap_usd" numeric) TO "service_role";

REVOKE ALL ON FUNCTION "public"."set_placement_state"("p_placement_id" "uuid", "p_state" "text", "p_disk_gb" integer, "p_at" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."set_placement_state"("p_placement_id" "uuid", "p_state" "text", "p_disk_gb" integer, "p_at" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."set_spend_cap"("p_cap_usd" numeric) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."set_spend_cap"("p_cap_usd" numeric) TO "authenticated";
GRANT ALL ON FUNCTION "public"."set_spend_cap"("p_cap_usd" numeric) TO "service_role";

REVOKE ALL ON FUNCTION "public"."spend_cap_candidates"("p_now" timestamp with time zone) FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."spend_cap_candidates"("p_now" timestamp with time zone) TO "service_role";

REVOKE ALL ON FUNCTION "public"."visible_installation_ids"() FROM PUBLIC;
GRANT ALL ON FUNCTION "public"."visible_installation_ids"() TO "authenticated";
GRANT ALL ON FUNCTION "public"."visible_installation_ids"() TO "service_role";

REVOKE ALL ON FUNCTION "treq_internal"."admin_config_validate"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."billed_nanousd"("p_cost" numeric, "p_markup_bps" integer, "p_billing_mode" "text") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."billed_running_nanousd_per_sec"("p_machine_type_id" "text", "p_billing_mode" "text", "p_fallback" numeric) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."billed_stopped_nanousd_per_gb_sec"("p_machine_type_id" "text", "p_billing_mode" "text", "p_fallback" numeric) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."byos_markup_bps"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."capture_migration_fence"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."clear_remote_lapse_on_entitlement"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."cloud_access"("p_user_id" "uuid", "p_org_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."cloud_spend_status"("p_user_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."instance_cloud_entitled"("p_user_id" "uuid", "p_org_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."month_spend_nanousd"("p_user_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."org_spend_cap_max_usd"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."org_spend_nanousd"("p_org_id" "uuid", "p_user_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."org_spend_window_start"("p_org_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organization_cloud_settings_json"("p_org_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organization_drop_member"("p_org_id" "uuid", "p_user_id" "uuid", "p_successor" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organization_has_team"("p_org_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organization_role"("p_org_id" "uuid", "p_user_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organization_seats_used"("p_org_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."organizations_on_account_delete"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."placement_billing_org"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."placements_byos_guard"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."provider_credential_delete_vault"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."prune_user_config_versions"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."record_trial_claim"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."remote_instance_disk_quota"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."require_organization_manager"("p_org_id" "uuid", "p_actor" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."require_organization_owner"("p_org_id" "uuid", "p_actor" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."spend_cap_max_usd"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."spend_status"("p_user_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."spend_window_start"("p_user_id" "uuid", "p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."split_repriced_intervals"("p_now" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."subscription_entitles"("p_status" "text", "p_current_period_end" timestamp with time zone) FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."trial_email_key"("p_email" "text") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."usage_interval_billing_org"() FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."user_billing_org"("p_user_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."user_can_byos"("p_user_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."user_has_personal_pro"("p_user_id" "uuid") FROM PUBLIC;

REVOKE ALL ON FUNCTION "treq_internal"."user_has_pro"("p_user_id" "uuid") FROM PUBLIC;

GRANT ALL ON TABLE "public"."billing_customers" TO "service_role";
GRANT SELECT ON TABLE "public"."billing_customers" TO "authenticated";

GRANT ALL ON TABLE "public"."billing_events" TO "service_role";

GRANT ALL ON TABLE "public"."billing_subscriptions" TO "service_role";
GRANT SELECT ON TABLE "public"."billing_subscriptions" TO "authenticated";

GRANT ALL ON TABLE "public"."billing_trial_claims" TO "service_role";

GRANT ALL ON TABLE "public"."desktop_auth_tokens" TO "anon";
GRANT ALL ON TABLE "public"."desktop_auth_tokens" TO "authenticated";
GRANT ALL ON TABLE "public"."desktop_auth_tokens" TO "service_role";

GRANT ALL ON TABLE "public"."github_app_installations" TO "anon";
GRANT ALL ON TABLE "public"."github_app_installations" TO "authenticated";
GRANT ALL ON TABLE "public"."github_app_installations" TO "service_role";

GRANT ALL ON TABLE "public"."github_install_intents" TO "anon";
GRANT ALL ON TABLE "public"."github_install_intents" TO "authenticated";
GRANT ALL ON TABLE "public"."github_install_intents" TO "service_role";

GRANT ALL ON TABLE "public"."github_repositories" TO "anon";
GRANT ALL ON TABLE "public"."github_repositories" TO "authenticated";
GRANT ALL ON TABLE "public"."github_repositories" TO "service_role";

GRANT ALL ON TABLE "public"."github_user_tokens" TO "service_role";

GRANT ALL ON TABLE "public"."github_webhook_receipts" TO "anon";
GRANT ALL ON TABLE "public"."github_webhook_receipts" TO "authenticated";
GRANT ALL ON TABLE "public"."github_webhook_receipts" TO "service_role";

GRANT ALL ON TABLE "public"."linear_oauth_intents" TO "anon";
GRANT ALL ON TABLE "public"."linear_oauth_intents" TO "authenticated";
GRANT ALL ON TABLE "public"."linear_oauth_intents" TO "service_role";

GRANT ALL ON TABLE "public"."linear_oauth_tokens" TO "anon";
GRANT ALL ON TABLE "public"."linear_oauth_tokens" TO "authenticated";
GRANT ALL ON TABLE "public"."linear_oauth_tokens" TO "service_role";

GRANT ALL ON TABLE "public"."machine_type_prices" TO "service_role";

GRANT ALL ON TABLE "public"."organization_cloud_settings" TO "service_role";

GRANT ALL ON TABLE "public"."organization_invites" TO "service_role";

GRANT SELECT("id") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("org_id") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("email") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("invited_by") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("created_at") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("expires_at") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("accepted_at") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("accepted_by") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT SELECT("revoked_at") ON TABLE "public"."organization_invites" TO "authenticated";

GRANT ALL ON TABLE "public"."organization_members" TO "service_role";
GRANT SELECT ON TABLE "public"."organization_members" TO "authenticated";

GRANT ALL ON TABLE "public"."organization_projects" TO "authenticated";
GRANT ALL ON TABLE "public"."organization_projects" TO "service_role";

GRANT ALL ON TABLE "public"."organizations" TO "service_role";
GRANT SELECT ON TABLE "public"."organizations" TO "authenticated";

GRANT ALL ON TABLE "public"."pro_provider_defaults" TO "service_role";

GRANT SELECT,INSERT,REFERENCES,DELETE,TRIGGER,TRUNCATE,MAINTAIN ON TABLE "public"."profiles" TO "anon";
GRANT SELECT,INSERT,REFERENCES,DELETE,TRIGGER,TRUNCATE,MAINTAIN ON TABLE "public"."profiles" TO "authenticated";
GRANT ALL ON TABLE "public"."profiles" TO "service_role";

GRANT UPDATE("email") ON TABLE "public"."profiles" TO "authenticated";

GRANT UPDATE("full_name") ON TABLE "public"."profiles" TO "authenticated";

GRANT UPDATE("avatar_url") ON TABLE "public"."profiles" TO "authenticated";

GRANT UPDATE("updated_at") ON TABLE "public"."profiles" TO "authenticated";

GRANT ALL ON TABLE "public"."provider_machine_types" TO "service_role";

GRANT ALL ON TABLE "public"."remote_audit_events" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_audit_events" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_audit_retention_config" TO "service_role";

GRANT ALL ON TABLE "public"."remote_client_keys" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_client_keys" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_endpoint_authorized_keys" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_endpoint_authorized_keys" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_endpoint_host_keys" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_endpoint_host_keys" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_endpoints" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_endpoints" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_gateway_secrets" TO "service_role";

GRANT ALL ON TABLE "public"."remote_instance_activity" TO "service_role";

GRANT ALL ON TABLE "public"."remote_instances" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_instances" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_instance_health" TO "service_role";

GRANT ALL ON TABLE "public"."remote_instance_operations" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_instance_operations" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_integration_secrets" TO "service_role";

GRANT ALL ON TABLE "public"."remote_process_pins" TO "service_role";

GRANT ALL ON TABLE "public"."remote_provider_credentials" TO "service_role";

GRANT SELECT("id") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("owner_user_id") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("provider_kind") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("label") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("validated_at") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("invalid_at") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT SELECT("created_at") ON TABLE "public"."remote_provider_credentials" TO "authenticated";

GRANT ALL ON TABLE "public"."remote_recent_failures" TO "service_role";

GRANT ALL ON TABLE "public"."remote_repositories" TO "service_role";
GRANT SELECT ON TABLE "public"."remote_repositories" TO "authenticated";

GRANT ALL ON TABLE "public"."sandbox_migration_steps" TO "service_role";

GRANT ALL ON TABLE "public"."sandbox_migrations" TO "service_role";

GRANT ALL ON TABLE "public"."sandbox_providers" TO "service_role";

GRANT SELECT,REFERENCES,TRIGGER,TRUNCATE,MAINTAIN ON TABLE "public"."size_tiers" TO "authenticated";
GRANT ALL ON TABLE "public"."size_tiers" TO "service_role";

GRANT ALL ON TABLE "public"."spend_caps" TO "service_role";

GRANT ALL ON TABLE "public"."subscriptions" TO "anon";
GRANT ALL ON TABLE "public"."subscriptions" TO "authenticated";
GRANT ALL ON TABLE "public"."subscriptions" TO "service_role";

GRANT ALL ON TABLE "public"."usage_intervals" TO "service_role";

GRANT ALL ON TABLE "public"."usage_reports" TO "service_role";

GRANT ALL ON TABLE "public"."user_cloud_profiles" TO "service_role";

GRANT ALL ON TABLE "public"."user_config_snapshots" TO "service_role";

GRANT ALL ON TABLE "public"."user_notifications" TO "service_role";
GRANT SELECT ON TABLE "public"."user_notifications" TO "authenticated";

ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON SEQUENCES TO "postgres";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON SEQUENCES TO "anon";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON SEQUENCES TO "authenticated";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON SEQUENCES TO "service_role";

ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON FUNCTIONS TO "postgres";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON FUNCTIONS TO "anon";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON FUNCTIONS TO "authenticated";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON FUNCTIONS TO "service_role";

ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON TABLES TO "postgres";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON TABLES TO "anon";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON TABLES TO "authenticated";
ALTER DEFAULT PRIVILEGES FOR ROLE "postgres" IN SCHEMA "public" GRANT ALL ON TABLES TO "service_role";

-- Vault secret the Stripe wrapper reads (api_key_name 'stripe'). A placeholder
-- locally; production sets the real key in vault.secrets.
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM vault.secrets WHERE name = 'stripe') THEN
    PERFORM vault.create_secret('sk_test_placeholder', 'stripe', 'Stripe API key for Wrappers');
  END IF;
END $$;

-- Triggers on auth.users (the dump skips the auth schema).
CREATE TRIGGER on_auth_user_created AFTER INSERT ON auth.users FOR EACH ROW EXECUTE FUNCTION public.handle_new_user();
CREATE TRIGGER on_auth_user_deleted_organizations BEFORE DELETE ON auth.users FOR EACH ROW EXECUTE FUNCTION treq_internal.organizations_on_account_delete();

-- Reference data.
INSERT INTO public.sandbox_providers (kind, display_name, status, billing_granularity_sec, capabilities, health, updated_at) VALUES
	('boat', 'Boat', 'active', 1, '{"execApi": true, "tcpProxy": true, "stopKeepsDisk": true, "serviceSupervisor": false}', 'ok', now()),
	('local', 'Local stub', 'active', 1, '{"execApi": true, "tcpProxy": false, "stopKeepsDisk": true, "serviceSupervisor": true}', 'ok', now()),
	('daytona', 'Daytona', 'active', 1, '{"execApi": true, "tcpProxy": true, "stopKeepsDisk": true, "serviceSupervisor": false}', 'ok', now()),
	('fly_machines', 'Fly Machines', 'active', 1, '{"execApi": true, "tcpProxy": true, "stopKeepsDisk": true, "serviceSupervisor": false}', 'ok', now()),
	('e2b', 'E2B', 'active', 1, '{"execApi": true, "tcpProxy": true, "stopKeepsDisk": true, "serviceSupervisor": false}', 'ok', now()),
	('cloudflare', 'Cloudflare', 'active', 1, '{"execApi": true, "tcpProxy": true, "stopKeepsDisk": false, "serviceSupervisor": false}', 'ok', now());

INSERT INTO public.size_tiers (id, label, vcpu, ram_gib, min_disk_gb, sort) VALUES
	('s', 'Small', 2, 4, 10, 1),
	('m', 'Medium', 4, 8, 40, 2),
	('l', 'Large', 8, 16, 100, 3),
	('xl', 'Extra large', 16, 32, 200, 4);

INSERT INTO public.provider_machine_types (id, provider_kind, vendor_type, tier_id, vcpu, ram_gib, disk_gb, regions, selectable) VALUES
	('boat:small', 'boat', 'small', 's', 2, 4, 12, '{eu_west}', true),
	('boat:default', 'boat', 'default', 'm', 4, 8, 50, '{eu_west}', true),
	('boat:large', 'boat', 'large', 'l', 8, 16, 125, '{eu_west}', true),
	('boat:xlarge', 'boat', 'xlarge', 'xl', 16, 32, 251, '{eu_west}', true),
	('local:s', 'local', 'local', 's', 2, 4, 10, '{us_east,us_west,eu_west,ap_southeast}', false),
	('local:m', 'local', 'local', 'm', 4, 8, 40, '{us_east,us_west,eu_west,ap_southeast}', false),
	('daytona:s', 'daytona', 's', 's', 2, 4, 10, '{us_east,us_west,eu_west}', true),
	('daytona:m', 'daytona', 'm', 'm', 4, 8, 40, '{us_east,us_west,eu_west}', true),
	('daytona:l', 'daytona', 'l', 'l', 8, 16, 100, '{us_east,us_west,eu_west}', false),
	('daytona:xl', 'daytona', 'xl', 'xl', 16, 32, 200, '{us_east,us_west,eu_west}', false),
	('fly_machines:s', 'fly_machines', 'shared-cpu-2x:4096', 's', 2, 4, 10, '{us_east,us_west,eu_west,ap_southeast}', false),
	('fly_machines:m', 'fly_machines', 'performance-4x:8192', 'm', 4, 8, 40, '{us_east,us_west,eu_west,ap_southeast}', false),
	('fly_machines:l', 'fly_machines', 'performance-8x:16384', 'l', 8, 16, 100, '{us_east,us_west,eu_west,ap_southeast}', false),
	('fly_machines:xl', 'fly_machines', 'performance-16x:32768', 'xl', 16, 32, 200, '{us_east,us_west,eu_west,ap_southeast}', false),
	('e2b:s', 'e2b', 's', 's', 2, 4, 10, '{us_east,us_west,eu_west,ap_southeast}', true),
	('e2b:m', 'e2b', 'm', 'm', 4, 8, 40, '{us_east,us_west,eu_west,ap_southeast}', true),
	('e2b:l', 'e2b', 'l', 'l', 8, 16, 100, '{us_east,us_west,eu_west,ap_southeast}', true),
	('e2b:xl', 'e2b', 'xl', 'xl', 16, 32, 200, '{us_east,us_west,eu_west,ap_southeast}', true),
	('cloudflare:s', 'cloudflare', 's', 's', 2, 8, 16, '{us_east,us_west,eu_west,ap_southeast}', false),
	('cloudflare:m', 'cloudflare', 'm', 'm', 4, 12, 20, '{us_east,us_west,eu_west,ap_southeast}', false);

INSERT INTO public.machine_type_prices (id, machine_type_id, running_nanousd_per_sec, stopped_nanousd_per_gb_sec, markup_bps, effective_from, effective_to) VALUES
	(gen_random_uuid(), 'boat:small', 5000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'boat:default', 10000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'boat:large', 20000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'boat:xlarge', 55556, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'local:s', 1000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'local:m', 2000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'daytona:s', 46000, 30, 2000, now(), NULL),
	(gen_random_uuid(), 'daytona:m', 92000, 30, 2000, now(), NULL),
	(gen_random_uuid(), 'daytona:l', 184000, 30, 2000, now(), NULL),
	(gen_random_uuid(), 'daytona:xl', 368000, 30, 2000, now(), NULL),
	(gen_random_uuid(), 'fly_machines:s', 9661, 57, 2000, now(), NULL),
	(gen_random_uuid(), 'fly_machines:m', 50228, 57, 2000, now(), NULL),
	(gen_random_uuid(), 'fly_machines:l', 100457, 57, 2000, now(), NULL),
	(gen_random_uuid(), 'fly_machines:xl', 200913, 57, 2000, now(), NULL),
	(gen_random_uuid(), 'e2b:s', 46000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'e2b:m', 92000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'e2b:l', 184000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'e2b:xl', 368000, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'cloudflare:s', 61120, 0, 2000, now(), NULL),
	(gen_random_uuid(), 'cloudflare:m', 111400, 0, 2000, now(), NULL);

INSERT INTO public.pro_provider_defaults (tier_id, region, machine_type_id, computed_at) VALUES
	('l', 'ap_southeast', 'boat:large', now()),
	('l', 'eu_west', 'boat:large', now()),
	('l', 'us_east', 'boat:large', now()),
	('l', 'us_west', 'boat:large', now()),
	('m', 'ap_southeast', 'boat:default', now()),
	('m', 'eu_west', 'boat:default', now()),
	('m', 'us_east', 'boat:default', now()),
	('m', 'us_west', 'boat:default', now()),
	('s', 'ap_southeast', 'boat:small', now()),
	('s', 'eu_west', 'boat:small', now()),
	('s', 'us_east', 'boat:small', now()),
	('s', 'us_west', 'boat:small', now()),
	('xl', 'ap_southeast', 'boat:xlarge', now()),
	('xl', 'eu_west', 'boat:xlarge', now()),
	('xl', 'us_east', 'boat:xlarge', now()),
	('xl', 'us_west', 'boat:xlarge', now());

INSERT INTO public.remote_audit_retention_config (id, retention_days, team_retention_days) VALUES
	(true, 1, 7);

INSERT INTO treq_internal.admin_config_schemas (key, schema) VALUES
	('byos_markup_bps', '{"type":"integer","minimum":0,"maximum":10000}'),
	('spend_cap_max_usd', '{"type":"number","minimum":5}'),
	('list_prices', '{
    "type": "object",
    "required": ["tiers", "stopped_disk"],
    "properties": {
      "tiers": {
        "type": "object",
        "required": ["s", "m", "l", "xl"],
        "additionalProperties": {"type":"object","required":["managed_usd_per_hour","byos_usd_per_hour"],"properties":{"managed_usd_per_hour":{"type":"number","minimum":0},"byos_usd_per_hour":{"type":"number","minimum":0}}}
      },
      "stopped_disk": {
        "type": "object",
        "required": ["managed_usd_per_gb_month", "byos_usd_per_gb_month"],
        "properties": {
          "managed_usd_per_gb_month": {"type": "number", "minimum": 0},
          "byos_usd_per_gb_month": {"type": "number", "minimum": 0}
        }
      }
    }
  }'),
	('test_coupon', '{
    "type": "object",
    "required": ["emails", "coupon_id"],
    "properties": {
      "emails": {"type": "array", "items": {"type": "string"}},
      "coupon_id": {"type": "string"}
    }
  }');

INSERT INTO treq_internal.admin_config (key, value, description, updated_at) VALUES
	('list_prices', '{"tiers": {"l": {"byos_usd_per_hour": 0.034, "managed_usd_per_hour": 0.80}, "m": {"byos_usd_per_hour": 0.017, "managed_usd_per_hour": 0.40}, "s": {"byos_usd_per_hour": 0.0085, "managed_usd_per_hour": 0.20}, "xl": {"byos_usd_per_hour": 0.068, "managed_usd_per_hour": 1.60}}, "stopped_disk": {"byos_usd_per_gb_month": 0.004, "managed_usd_per_gb_month": 0.10}}', 'Cloud workspace prices per size tier (US$/hour) and for stopped disk (US$/GB-month), managed and BYOS. Takes effect on the next hourly usage report.', now()),
	('byos_markup_bps', '500', 'BYOS fee in basis points of provider cost, used where a size has no list price (500 = 5%).', now()),
	('spend_cap_max_usd', '1000', 'Highest monthly spend cap (US$) a user can set.', now()),
	('test_coupon', '{"emails": [], "coupon_id": ""}', 'Internal test account emails and the Stripe coupon applied to their checkouts (100% off). An empty list or coupon_id disables it.', now());

-- pg_cron jobs. remote-admin jobs are no-ops until Vault holds
-- remote_admin_url and remote_admin_api_key (see invoke_remote_admin).
SELECT cron.schedule('prune-expired-organization-invites', '23 3 * * *', 'select public.prune_expired_organization_invites()');
SELECT cron.schedule('remote-admin-report-usage', '7 * * * *', 'select public.invoke_remote_admin(''report_usage'')');
SELECT cron.schedule('remote-admin-sweep-lapsed-instances', '17 * * * *', 'select public.invoke_remote_admin(''sweep_lapsed_instances'')');
SELECT cron.schedule('remote-admin-enforce-spend-caps', '2,17,32,47 * * * *', 'select public.invoke_remote_admin(''enforce_spend_caps'')');
SELECT cron.schedule('remote-admin-prune-audit-events', '23 3 * * *', 'select public.invoke_remote_admin(''prune_audit_events'')');
SELECT cron.schedule('remote-admin-advance-migrations', '41 * * * *', 'select public.invoke_remote_admin(''advance_migrations'')');
SELECT cron.schedule('remote-admin-destroy-retired-placements', '41 * * * *', 'select public.invoke_remote_admin(''destroy_retired_placements'')');
SELECT cron.schedule('remote-admin-enforce-idle', '*/5 * * * *', 'select public.invoke_remote_admin(''enforce_idle'')');

-- Restore the default privileges dropped at the top of this file.
DO $$
DECLARE
  r record;
BEGIN
  FOR r IN SELECT * FROM pg_temp.baseline_default_acl LOOP
    EXECUTE format('ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT %s ON %s TO %I',
      r.privilege_type,
      CASE r.objtype WHEN 'r' THEN 'TABLES' WHEN 'S' THEN 'SEQUENCES' WHEN 'f' THEN 'FUNCTIONS' END,
      r.grantee);
  END LOOP;
END $$;
DROP TABLE pg_temp.baseline_default_acl;
