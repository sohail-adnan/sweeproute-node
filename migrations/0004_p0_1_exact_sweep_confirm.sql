-- P0-1: Prevent reusing the same on-chain tx_hash across multiple sweep batches.
CREATE UNIQUE INDEX IF NOT EXISTS uq_sweep_batches_tx_hash
    ON sweep_batches (lower(tx_hash))
    WHERE tx_hash IS NOT NULL;
