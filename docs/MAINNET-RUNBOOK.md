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

## 2. Remaining mainnet-day sections

Configuration swap list, factory deploy order, relayer gas
funding, first-invoice smoke test and rollback are completed with
the deploy-scripts and config-swap packets of the mainnet
readiness train. Until then this runbook stays NOT EXECUTED.
