# Cloud-outage operator proof

Status: preparation only. Proof is not done until every step below passes
with evidence, after the operator test2 proof
(`docs/OPERATOR-TEST2-PROOF-CHECKLIST.md`).

## Rule

- Testnet only: Base Sepolia (`84532`) or BSC testnet (`97`).
- No mainnet. No real money. No private key in the script, shell history,
  logs or chat. Payment is made by the operator's own test wallet.
- Secrets come from environment variables only and are never printed.
  `OPERATOR_BASE_URL` must be `https` (`http` only for localhost), or the
  script refuses to send the bearer/API key. Exact means exact: an
  overpayment, a split that does not add up to the expected gross, or a
  repeat sweep trigger that queues a new batch all fail the proof.

## Sequence

1. Block cloud: restart the operator with
   `SWEEPROUTE_DISABLED_MODULES=config-sync`, or block cloud egress.
   `/api/cloud/status` must report standalone or unhealthy.
2. Check cloud merchant routes: all five `POST` routes and both `GET`
   routes must answer `410 Gone`.
3. Create the invoice on the operator only (`POST /api/v1/invoices`).
   Split must add up exactly: net + platform fee + operator fee.
4. Pay the exact expected amount from the test wallet.
5. Watcher must see the exact payment.
6. Trigger sweep once. A second trigger must queue nothing new.
7. Webhook must arrive exactly once.
8. Restore cloud. Wait for catch-up. Sweep and webhook counts must not
   grow: no duplicates.

## Run

Dry run, creates nothing:

```bash
python3 scripts/cloud_outage_proof.py
```

Execute on testnet, after test2 proof and funding:

```bash
export OPERATOR_BASE_URL=... OPERATOR_API_KEY=... OPERATOR_BEARER=...
export ORDER_ID=cloud-outage-1 BASE_AMOUNT=50000000 CONFIRM_TESTNET=1
python3 scripts/cloud_outage_proof.py --execute
# pay exact amount externally, then rerun with PAY_TX_HASH=0x...
```

Stop and report, do not retry blindly, if any step prints `BLOCKER`.
