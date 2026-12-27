-- C8.E4: external-sweep reconciliation. The sweeping tx may be shared by
-- several batches (one external sweepMany covering many deposits), so it
-- cannot live in tx_hash under uq_sweep_batches_tx_hash; record it apart.
ALTER TABLE sweep_batches
    ADD COLUMN IF NOT EXISTS external_tx_hash TEXT;
