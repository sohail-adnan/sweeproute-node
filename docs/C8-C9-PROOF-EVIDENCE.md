# C8 / C9 proof evidence (2026-12-26)

## C8 — automated relayer sweep, Base Sepolia testnet (real deposit)

Node deployed on alphaminds through Coolify at commit
`b50ea42ff4febb016dd95096995ee591d6c575ff` (main after PR #154), with
`RELAYER_URL=https://relayer-testnet.blackbyte.net/submit` and
`RELAYER_AUTH_TOKEN` wired into the Coolify application environment
(token copied vault-to-vault from the relayer service; value never printed).
Relayer allowlist: chainId 84532 only, factory
`0x1b09B1021B09C129F07267a1B3dc30c00702d7C0` only, `sweepMany` only.

Payer balance checked first: 1,081,500 raw testnet USDC (1.0815) and
43,147,631,386,643 wei testnet ETH. No real funds moved.

Flow, with **no** `/api/sweeps/trigger`, `/submitted`, or `/confirmed` calls
(the earlier manual-submission proof is superseded by this run):

- Invoice `node-c8-relayer-proof-20261226-1`, payment
  `f9d3a9f8-24ca-4306-a2e1-97badb4762a2`, gross 1,050,000 raw USDC,
  deposit `0xf17ec305dADfc8EF9Af394E1936c9bf7C3cbC12C`.
- Real deposit transfer tx
  `0x875209429df20093d837307c6795e55f0d88beb0a669b6358378cf33be9e983c`,
  block 76949045. Watcher marked the payment `complete`.
- Sweeper auto-queued batch `abc1c3e0-ca84-4504-b749-5a102f9b32cc`
  (`triggerMode: auto`, created 2026-12-26T19:01:42Z), submitted it through
  the relayer, and the receipt poller auto-confirmed it
  (2026-12-26T19:02:44Z). Webhooks `payment.complete`, `sweep.submitted`,
  and `sweep.confirmed` were all delivered.
- Sweep tx `0x146ab87159ea0a085d002eab864d19f6539e38a12808f608457f7d405b0869b8`,
  block 76949188, receipt `status 0x1`, target the pinned factory, sender the
  gas-only relayer wallet `0x068A5Ed8d1e216628B5F58d2B2cF579f6c4a1162`.
- `BatchSweepCompleted` counts total/swept/empty/skipped/failed =
  `[1, 1, 0, 0, 0]`.
- Exact split transfer legs from the deposit address: platform fee
  1,010,500 to `0x068A5Ed8d1e216628B5F58d2B2cF579f6c4a1162`, operator fee
  21,000 to `0x3C44CdDdB6a900fa2b585dd299e03d12FA4293BC`, merchant net
  18,500 to `0x70997970C51812dc3A010C7d01b50e0d17dc79C8`
  (sum = gross 1,050,000). Deposit balance after: 0.
- Balance deltas: merchant +18,500, operator +21,000, payer/platform
  −39,500 (= platform fee − gross, same wallet).

## C9 — DB-backed reorg proof (real PostgreSQL)

`c9_db_backed_reorg_downgrades_complete_payment_and_never_advances_cursor_on_error`
in `src/watcher/tests.rs` drives `sync_chain_once` against a real PostgreSQL
database (CI Postgres service; `SWEEPROUTE_TEST_DATABASE_URL`, fails closed
when unset) with a mock RPC:

1. A `complete` unswept payment whose deposit vanishes from canonical
   `eth_getLogs` on rescan is downgraded to `pending` with received amount 0,
   the deposit event is marked `removed`, exactly one downgrade webhook is
   enqueued (`payment.pending`, `reorged=true`, `previousStatus=complete`),
   and the cursor advances on success.
2. An `eth_getLogs` chunk/RPC error fails the sync, the cursor does not
   advance, and the complete payment is not downgraded on missing data.
3. A DB-layer error (recorded event key replayed with a different amount)
   fails the sync, the cursor does not advance, and the complete payment is
   left untouched.
