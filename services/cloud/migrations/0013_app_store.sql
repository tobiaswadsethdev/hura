-- Paying through the App Store, from the iPhone, beside Stripe: the
-- subscription's original transaction, which every renewal of it shares,
-- and the subscription as Apple last said.

alter table accounts add column app_store_transaction text unique;
-- `{original_transaction_id, product_id, status, expires_at, auto_renew,
-- environment}`, or null.
alter table accounts add column app_store jsonb;
