-- github-webhook looks receipts up by payload_hash to refuse a signed body
-- replayed under a new X-GitHub-Delivery id.
create index idx_webhook_receipts_payload_hash
  on public.github_webhook_receipts (payload_hash);
