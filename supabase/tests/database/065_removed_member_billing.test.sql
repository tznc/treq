-- 088_removed_member_billing.sql: a removed member's spend status no longer
-- shows the organization's spend and caps, and joining a Team keeps the
-- deletion clock of a lapsed personal workspace running.
begin;
select plan(5);

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-0000000065a1', 'rm-owner@example.com'),
  ('00000000-0000-0000-0000-0000000065a2', 'rm-member@example.com'),
  ('00000000-0000-0000-0000-0000000065a3', 'rm-joiner@example.com');
insert into public.organizations (id, name) values ('00000000-0000-0000-0000-0000000065f1', 'Removal');
insert into public.organization_members (org_id, user_id, role) values
  ('00000000-0000-0000-0000-0000000065f1', '00000000-0000-0000-0000-0000000065a1', 'owner'),
  ('00000000-0000-0000-0000-0000000065f1', '00000000-0000-0000-0000-0000000065a2', 'member');
insert into public.billing_subscriptions
  (stripe_subscription_id, stripe_customer_id, owner_type, owner_id, plan, status, current_period_end, stripe_event_created)
values
  ('sub_rm_team', 'cus_rm_team', 'organization', '00000000-0000-0000-0000-0000000065f1', 'team', 'active', now() + interval '30 days', now());
insert into public.remote_instances (id, owner_user_id, provider_kind, region, size_preset, status, tier_id, machine_type_id, billing_org_id, lapsed_at)
values
  ('00000000-0000-0000-0000-0000000065b1', '00000000-0000-0000-0000-0000000065a2', 'boat', 'eu_west', 'small',
   'ready', 's', 'boat:small', '00000000-0000-0000-0000-0000000065f1', null),
  ('00000000-0000-0000-0000-0000000065b2', '00000000-0000-0000-0000-0000000065a3', 'boat', 'eu_west', 'small',
   'suspended', 's', 'boat:small', null, now() - interval '20 days');

set local role authenticated;
select set_config('request.jwt.claims', '{"sub":"00000000-0000-0000-0000-0000000065a2","role":"authenticated"}', true);
select is(public.get_spend_status()->>'scope', 'organization', 'a member sees the spend of the organization they bill to');
reset role;

select public.organization_remove_member('00000000-0000-0000-0000-0000000065a1',
  '00000000-0000-0000-0000-0000000065f1', '00000000-0000-0000-0000-0000000065a2');

set local role authenticated;
select set_config('request.jwt.claims', '{"sub":"00000000-0000-0000-0000-0000000065a2","role":"authenticated"}', true);
select is(public.get_spend_status()->>'scope', 'personal', 'a removed member''s spend status is personal');
select ok(not (public.get_spend_status() ?| array['org_id', 'org_cap_usd', 'org_spent_usd']),
  'a removed member sees none of the organization''s spend or caps');
reset role;

select is((public.organization_accept_invite('00000000-0000-0000-0000-0000000065a3',
  public.organization_invite('00000000-0000-0000-0000-0000000065a1',
    '00000000-0000-0000-0000-0000000065f1', 'rm-joiner@example.com')->>'token'))->>'result',
  'joined', 'a user with a lapsed personal workspace joins a Team');
select isnt((select lapsed_at from public.remote_instances where id = '00000000-0000-0000-0000-0000000065b2'),
  null, 'joining a Team does not reset the deletion clock of a personal workspace Team does not pay for');

select * from finish();
rollback;
