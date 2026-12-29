# SweepRoute BSC testnet (chain 97) runbook

> **STATUS: NOT EXECUTED against the live testnet.** The fork
> rehearsal in section 3 was executed on a local Anvil fork only
> during the 2026-12-29 readiness train. No factory has been
> deployed to the real BSC testnet, and no tBNB has been spent.

## 1. What is ready

Chain 97 is configured exactly like the other testnet, Base
Sepolia (84532), through the central config set only (PR 275
pattern, CONTRACTS.md C32). No `MAINNET_ENABLED` is involved:
chain 97 is a testnet, and a configured mainnet factory in the
same load is still refused while the mainnet gate is off.

| Key | BSC testnet value |
| --- | --- |
| `BSC_TESTNET_FACTORY` | the deployed chain-97 factory address (section 3, step 5) |
| `BSC_TESTNET_USDT` | `0x337610d27c682E347C9cD60BD4b3b107C9d34dDd` (pinned once in `sweeproute-core`; a different value fails startup closed) |
| `PLATFORM_COLLECTOR_97` | `0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199` (the rotation collector) |
| `BSC_TESTNET_CONFIRMATIONS` | empty keeps the default of 3 (minimum 1) |
| `WATCHER_START_BLOCK_97` | the factory deployment block, so the watcher starts at the factory's birth |
| `BSC_TESTNET_RPC_URL` / `BSC_TESTNET_RPC_URL_REF` | BSC testnet endpoints (secret reference form preferred; RPC URLs may embed API keys) |

Token decimals are 18 for chain 97, pinned by the C11.E5
integrity preflight together with the token above. After setting
the keys, restart the node and run `sweeproute-node config-plan`:
`chain_97.state` must render `enabled` with the factory, token,
collector and confirmation values above.

## 2. Collector

The factory is deployed with the rotation collector
`0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199` as its platform fee
collector, and the same address is the `PLATFORM_COLLECTOR_97`
pin. It is a public testnet address only; the node holds no key
for it. Later collector changes follow the signed C30 flow
(second approval, notice period, operator veto) starting from
this pin.

## 3. Factory deploy order

All steps use `scripts/testnet/` and the contracts repo's own
ceremony at the pinned revision, staged by
`scripts/mainnet/setup_fork_project.sh`.

1. Rehearse on the fork: run `scripts/testnet/fork_cycle.sh`.
   It starts Anvil with chain id 97, etches the fork mock token
   at the pinned `BSC_TESTNET_USDT` address, predicts the CREATE2
   factory address for the rotation collector, deploys through
   the guarded wrapper, and runs a full pay-and-sweep cycle.
   The 2026-12-29 rehearsal landed the factory at the predicted
   address `0x05525c2416FBDBdC45c39cbC111c2b44E319582a` and split
   10 units exactly: merchant 8.7, operator 0.2, platform 1.1
   (the $1 flat + 1% platform terms at 18 decimals). The
   `EXPECTED_INIT_CODE_HASH` must equal the `sweeproute-core`
   pin on every run; a mismatch is a hard stop.
2. Guard rule: `scripts/testnet/deploy_factory.sh` allows a
   loopback RPC with no flags. Any other RPC is refused unless
   both `BSC_TESTNET_DEPLOY_ENABLED=true` (exact) and
   `BSC_TESTNET_DEPLOY_CONFIRM=DEPLOY TO BSC TESTNET` (exact
   typed string) are set. The mainnet flags are not an unlock
   for this wrapper.
3. Parked live leg: live BSC testnet factory deployment awaits
   tBNB faucet funding of the deployer by Sohail, then the
   guarded deploy script run. Until the deployer holds tBNB from
   a human faucet session, steps 4–5 do not start.
4. Testnet only, after step 3: run `deploy_factory.sh` against
   the BSC testnet RPC in simulation first, with
   `FEE_COLLECTOR` and `CONFIRM_FEE_COLLECTOR` set to the
   rotation collector, the collector in
   `ALLOWED_FEE_COLLECTORS`, and `PINNED_TOKEN` /
   `CONFIRM_PINNED_TOKEN` set to the pinned testnet USDT.
   Confirm the simulated factory address equals the predicted
   `EXPECTED_FACTORY_ADDRESS` before anyone broadcasts.
5. Broadcast (`deploy_factory.sh --broadcast`, `PRIVATE_KEY` in
   the deployer environment only). Record the factory address
   and the deployment block for section 1's keys.
6. Set the section 1 keys, restart, and check `config-plan`.

## 4. First-invoice smoke test

1. Create one real testnet invoice for 10 USDT on chain 97.
2. Pay it from a testnet wallet. Watch the node: the watcher
   must confirm it after the configured confirmations, the sweep
   must split exactly (at the default terms: merchant 8.7,
   operator 0.2, platform 1.1), the platform share must land on
   the rotation collector, the deposit forwarder must end at
   zero, and the merchant webhook must answer 200 exactly once.

## 5. Rollback

Removing `BSC_TESTNET_FACTORY` (or setting it back to the zero
address) turns chain 97 off in the same config change; already
locked chain-97 deposits keep sweeping only while the factory
stays configured, so let open deposits settle first. Other
chains, testnet or mainnet, are untouched.

> **STATUS: NOT EXECUTED.** Nothing in sections 3.4–4 has been
> run against the live BSC testnet. The fork rehearsal behind
> section 3.1 was executed on a local fork only, during the
> 2026-12-29 readiness train.
