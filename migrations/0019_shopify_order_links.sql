-- Shopify product integration (feature `shopify`, default-off):
-- order-to-invoice bridge outcomes.
--
-- One row per (shop, Shopify order id): the row is written
-- before any invoice is created, so a duplicate webhook
-- delivery can never create a second invoice, and every outcome
-- (created, duplicate, ignored with reason, transient failure)
-- is visible on the status surface instead of being swallowed.

CREATE TABLE IF NOT EXISTS shopify_order_links (
    id               UUID PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    shop_domain      TEXT NOT NULL,
    shopify_order_id BIGINT NOT NULL,
    payment_id       UUID REFERENCES payments(id) ON DELETE SET NULL,
    status           TEXT NOT NULL CHECK (status IN (
                         'processing', 'invoice_created', 'awaiting_payment',
                         'unlinked', 'unsupported_currency', 'rejected',
                         'failed_transient', 'invalid_payload'
                     )),
    detail           TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (shop_domain, shopify_order_id)
);

CREATE INDEX IF NOT EXISTS idx_shopify_order_links_shop
    ON shopify_order_links(shop_domain, created_at DESC);
