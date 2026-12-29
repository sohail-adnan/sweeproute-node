# SweepRoute mainnet-day runbook

> **STATUS: NOT EXECUTED.** This document is a preparation checklist
> only. No mainnet deployment, no real wallet or Safe creation, no
> real money and no mainnet RPC write has happened. Every step below
> is written for a future mainnet day that needs its own explicit
> owner decision before step 1 begins.

## 1. Safe creation (platform collector and treasury)

Mainnet fee collection never lands on a single key. Two Safe
multisig wallets are created by the owners, by hand, in the Safe
web app. The node only ever holds their addresses as configuration
(`PLATFORM_SAFE_COLLECTOR`, `PLATFORM_TREASURY_SAFE`); it holds no
Safe key, calls no Safe API and cannot move Safe funds.

### 1.1 Platform collector Safe (2-of-3)

- Purpose: receives the platform fee share of every sweep on Base
  mainnet and BSC mainnet. It is the `platformFeeCollector` the
  factories are deployed with, and the target of every later
  collector change.
- Owners: three owner addresses, controlled by three separate
  people or three separate hardware wallets held apart. No owner
  address is a hot key on the operator node.
- Threshold: 2 of 3.
- Creation steps (mainnet day, owners only):
  1. Each owner prepares their own wallet and confirms the address
     out of band with the other owners (never through the node).
  2. In the Safe web app on Base, create a new Safe with the three
     owner addresses and threshold 2. Repeat on BSC with the same
     owners and threshold so both chains share one collector
     address where the owners choose the same deployment route.
  3. All owners open the Safe and confirm the owner list and the
     threshold on both chains.
  4. Record only the Safe address. It goes into the node central
     config as `PLATFORM_SAFE_COLLECTOR` and into the cloud signed
     config as the platform collector for chains 8453 and 56.

### 1.2 Treasury Safe (3-of-5)

- Purpose: cold holding for accumulated platform fees, swept from
  the collector Safe in batches. Never a sweep destination itself.
- Owners: five owner addresses, separate people or hardware
  wallets, overlapping the collector owners by at most two.
- Threshold: 3 of 5.
- Creation steps mirror section 1.1 with five owners and threshold
  3. Record only the address as `PLATFORM_TREASURY_SAFE`.

### 1.3 Collector changes after launch

A fee-collector change follows the C30 flow (signed cloud change,
second approval by a different admin, notice period, operator
veto) and is then executed by the collector Safe owners:

1. The change sits in its notice period in the node.
2. An operator admin fetches the Safe proposal bundle:
   `POST /api/platform-collector/safe-proposal` with
   `{"chainId": 8453}` (root or operator_admin session).
3. The returned bundle is a Safe Transaction Builder file whose
   single transaction carries the SHA-256 digest of the exact
   signed change. Import it into the Safe app for the collector
   Safe and check the digest and the new collector address against
   the cloud change record before signing.
4. Owners sign and execute in the Safe app. The node never signs.

## 2. Configuration keys to set (the complete swap list)

The testnet-to-mainnet swap is configuration only. The C31.E5
proof (`sweeproute-node config-plan`, plus
`scripts/mainnet/config_swap_proof.sh`) shows exactly 27 plan keys
change; in environment terms they are:

| Key | Mainnet-day value |
| --- | --- |
| `MAINNET_ENABLED` | `true` (exact; anything else keeps mainnet refused) |
| `BASE_FACTORY` | the deployed Base factory address (section 3) |
| `BSC_FACTORY` | the deployed BSC factory address (section 3) |
| `PLATFORM_COLLECTOR_8453` | the collector Safe address (section 1.1) |
| `PLATFORM_COLLECTOR_56` | the collector Safe address (section 1.1) |
| `PLATFORM_SAFE_COLLECTOR` | the collector Safe address |
| `PLATFORM_TREASURY_SAFE` | the treasury Safe address (section 1.2) |
| `BASE_RPC_URL` / `BASE_RPC_URL_REF` | production Base endpoints (secret reference form preferred) |
| `BSC_RPC_URL` / `BSC_RPC_URL_REF` | production BSC endpoints (secret reference form preferred) |
| `BASE_SEPOLIA_FACTORY`, `BSC_TESTNET_FACTORY` | removed (testnet chains turn off in the same change) |
| `PLATFORM_COLLECTOR_84532`, `PLATFORM_COLLECTOR_97` | removed with the testnet factories |
| `BASE_MAINNET_TOKEN`, `BSC_MAINNET_TOKEN` | optional cross-check pins; if set they must equal the `sweeproute-core` pinned token addresses or startup fails closed |
| `WATCHER_START_BLOCK_8453`, `WATCHER_START_BLOCK_56` | the factory deployment blocks, so the watcher starts at the factory's birth |
| `RELAYER_URL`, `RELAYER_ADDRESS`, `RELAYER_AUTH_TOKEN_REF` | the production relayer (same key names as testnet; values change with the deployment) |

Confirmation counts (`BASE_CONFIRMATIONS` 6, `BSC_CONFIRMATIONS`
12) keep their defaults unless the owner decides otherwise on the
day. After setting the keys, restart the node and run
`sweeproute-node config-plan`: the diff against the pre-launch
plan must show only the keys above. Any other difference is a
stop: the swap is configuration only, by proof, so an unexpected
diff means the deployment drifted from this runbook.

## 3. Factory deploy order (per chain, Base first)

All steps use `scripts/mainnet/` and the contracts repo's own
ceremony at the pinned revision. The fork rehearsal (steps 1–3)
is exactly what the readiness train already executed locally;
mainnet day repeats it with the real collector Safe address, then
runs the same wrapper against the real network.

1. Rehearse on the fork: run `prepare_mainnet_fork.sh`
   (`TARGET_CHAIN=8453`), then re-run the prediction with the real
   collector Safe address as the ceremony's `FEE_COLLECTOR`
   (the train's rehearsal used a stand-in contract, so its
   predicted address is rehearsal-only). The
   `EXPECTED_INIT_CODE_HASH` does not depend on the collector and
   must equal the `sweeproute-core` pin (the fork cycle asserts
   this on every run); a mismatch is a hard stop. Note the
   recomputed `EXPECTED_FACTORY_ADDRESS` for the Safe.
2. Run the ceremony in simulation against the fork
   (`deploy_factory.sh`), then broadcast on the fork and confirm
   the factory lands at `EXPECTED_FACTORY_ADDRESS` with
   `platformFeeCollector()` returning the Safe.
3. Repeat 1–2 for BSC (`TARGET_CHAIN=56`).
4. Mainnet only, after the section 2 keys are staged: run
   `deploy_factory.sh` against the production RPC in simulation
   first. The wrapper refuses any non-loopback RPC unless
   `MAINNET_ENABLED=true` and
   `MAINNET_DEPLOY_CONFIRM=DEPLOY TO MAINNET` are both set.
   Confirm the simulated factory address equals the predicted
   `EXPECTED_FACTORY_ADDRESS` before anyone broadcasts.
5. Broadcast (`deploy_factory.sh --broadcast`, `PRIVATE_KEY` in
   the deployer environment only). Record the factory address and
   the deployment block for section 2's keys.
6. Set the section 2 keys, restart, and check `config-plan`.

## 4. Relayer gas funding

The relayer pays sweep gas; it holds no merchant funds. Fund its
address on each chain before the first invoice:

- The node's low-gas alert threshold is `RELAYER_MIN_GAS_WEI`
  (default 0.001 ETH in wei). Keep the operating float at roughly
  fifty times the threshold per chain (about 0.05 ETH on Base,
  about 0.05 BNB on BSC at the default threshold) and top up when
  the alert fires; these are operating values the owner confirms
  on the day, not protocol constants.
- Fund from the treasury Safe by owner vote, never from a hot
  key with other duties. Record the funding transactions in the
  launch notes.

## 5. First-invoice smoke test

1. Create one real invoice for the smallest sensible amount
   (10 USDC on Base at the default terms) payable by an owner
   wallet.
2. Pay it from the owner wallet. Watch the node: the watcher must
   confirm it, the sweep must split exactly (at the default
   terms: merchant 8.7, operator 0.2, platform 1.1), the deposit
   forwarder must end at zero, and the merchant webhook must
   answer 200 exactly once.
3. Repeat on BSC with 10 USDT.
4. Only after both smoke tests pass does the pilot open to the
   selected merchant group.

## 6. Rollback

Setting `MAINNET_ENABLED` back to anything but exact `true` is
the rollback switch, with one ordering rule: the node refuses to
boot with a mainnet factory configured while the flag is off
(fail-closed by design), so a rollback is one atomic config
change, not two:

1. Pause new mainnet invoices from the cloud side (licence /
   collector controls) and let every open mainnet deposit sweep
   and settle — a deposit is only claimable while its factory
   stays configured.
2. In one change: set `MAINNET_ENABLED` off and remove
   `BASE_FACTORY` / `BSC_FACTORY` (and the mainnet collector
   pins). Restart. The node serves testnet only; testnet chains
   and already-locked testnet deposits are untouched.
3. Funds already swept to the collector Safe stay in the Safe;
   rollback never moves money backwards.

> **STATUS: NOT EXECUTED.** Nothing in sections 2–6 has been run
> against a live network. The fork rehearsals behind sections 3
> and the config-swap proof behind section 2 were executed on
> local forks only, during the 2026-12-29 readiness train.
