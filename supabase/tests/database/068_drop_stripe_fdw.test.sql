-- 091_drop_stripe_fdw.sql: the unused Stripe FDW and its Vault key are gone.
begin;
select plan(4);

select is_empty($$select foreign_table_name::text from information_schema.foreign_tables
                   where foreign_table_name in ('stripe_customers', 'stripe_subscriptions')$$,
  'no Stripe foreign tables');
select is_empty($$select srvname::text from pg_foreign_server where srvname = 'stripe_server'$$,
  'no Stripe foreign server');
select is_empty($$select fdwname::text from pg_foreign_data_wrapper where fdwname = 'stripe_wrapper'$$,
  'no Stripe foreign data wrapper');
select is_empty($$select name from vault.secrets where name = 'stripe'$$,
  'no Vault secret named stripe');

select * from finish();
rollback;
