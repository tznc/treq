-- 002's Stripe foreign tables, server and wrapper have been unused since
-- 025 moved billing to billing_subscriptions (025 noted that a later
-- migration drops them). The foreign tables are writable through the
-- Stripe API (rowid_column), and the Vault secret named stripe holds a
-- Stripe secret key that nothing reads: Edge Functions use
-- STRIPE_SECRET_KEY, and every other Vault read is by secret id.
drop foreign table if exists treq_internal.stripe_customers, treq_internal.stripe_subscriptions;
drop server if exists stripe_server;
drop foreign data wrapper if exists stripe_wrapper;
delete from vault.secrets where name = 'stripe';
