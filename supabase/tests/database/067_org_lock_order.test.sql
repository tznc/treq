-- 090_org_lock_order.sql. B-10: organization writes lock the organization
-- row before they check the actor's role, so a concurrent removal or
-- demotion cannot let a stale role finish an action. B-11: no organization
-- is deleted while a Team subscription that can still charge exists.
begin;
select plan(7);

select ok(
  (select bool_and(strpos(p.prosrc, 'for update') between 1 and strpos(p.prosrc, f.check_call))
     from (values
       ('public.organization_invite(uuid,uuid,text)', 'require_organization_manager'),
       ('public.organization_remove_member(uuid,uuid,uuid)', 'require_organization_owner'),
       ('public.organization_attach_installation(uuid,uuid,bigint)', 'require_organization_owner'),
       ('public.organization_revoke_invite(uuid,uuid)', 'organization_role')
     ) as f(fn, check_call)
     join pg_proc p on p.oid = f.fn::regprocedure),
  'invite, remove_member, attach_installation and revoke_invite lock the organization before the role check');

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000067a1', 'lock-owner@example.com'),
  ('00000000-0000-0000-0000-0000000067a2', 'lock-co-owner@example.com'),
  ('00000000-0000-0000-0000-0000000067a3', 'lock-solo@example.com');
insert into public.organizations (id, name) values
  ('00000000-0000-0000-0000-0000000067f1', 'Unpaid Team'),
  ('00000000-0000-0000-0000-0000000067f2', 'Co-owned Team'),
  ('00000000-0000-0000-0000-0000000067f3', 'Ended Team');
insert into public.organization_members (org_id, user_id, role) values
  ('00000000-0000-0000-0000-0000000067f1', '00000000-0000-0000-0000-0000000067a1', 'owner'),
  ('00000000-0000-0000-0000-0000000067f2', '00000000-0000-0000-0000-0000000067a1', 'owner'),
  ('00000000-0000-0000-0000-0000000067f2', '00000000-0000-0000-0000-0000000067a2', 'owner'),
  ('00000000-0000-0000-0000-0000000067f3', '00000000-0000-0000-0000-0000000067a3', 'owner');
insert into public.billing_subscriptions
  (stripe_subscription_id, stripe_customer_id, owner_type, owner_id, plan, status, current_period_end, stripe_event_created)
values
  ('sub_lock_unpaid', 'cus_lock_1', 'organization', '00000000-0000-0000-0000-0000000067f1', 'team', 'unpaid', now() + interval '30 days', now()),
  ('sub_lock_active', 'cus_lock_2', 'organization', '00000000-0000-0000-0000-0000000067f2', 'team', 'active', now() + interval '30 days', now()),
  ('sub_lock_ended', 'cus_lock_3', 'organization', '00000000-0000-0000-0000-0000000067f3', 'team', 'canceled', now() - interval '1 day', now());

set local role service_role;
select set_config('request.jwt.claims', '{"role":"service_role"}', true);
select throws_ok(
  $$select public.organization_delete('00000000-0000-0000-0000-0000000067a1', '00000000-0000-0000-0000-0000000067f1')$$,
  'PT409', null, 'an organization with an unpaid Team cannot be deleted');
select lives_ok(
  $$select public.organization_delete('00000000-0000-0000-0000-0000000067a3', '00000000-0000-0000-0000-0000000067f3')$$,
  'an organization whose Team has ended can be deleted');
reset role;

-- Two co-owners delete their accounts at once: both passed delete-account's
-- last-owner check, and the trigger runs for each in turn.
delete from auth.users where id = '00000000-0000-0000-0000-0000000067a2';
select is((select count(*)::int from public.organizations where id = '00000000-0000-0000-0000-0000000067f2'),
  1, 'the first co-owner leaves the organization to the other');
select throws_ok(
  $$delete from auth.users where id = '00000000-0000-0000-0000-0000000067a1'$$,
  'PT409', null, 'the last owner''s account deletion cannot delete an organization with a live Team');
select is((select count(*)::int from public.organizations where id = '00000000-0000-0000-0000-0000000067f2'),
  1, 'the organization and its Team stay');
select is((select count(*)::int from public.organizations where id = '00000000-0000-0000-0000-0000000067f3'),
  0, 'the ended Team''s organization was deleted');

select * from finish();
rollback;
