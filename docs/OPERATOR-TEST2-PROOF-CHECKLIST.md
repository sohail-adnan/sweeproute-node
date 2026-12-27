# Operator test2 proof preparation checklist

## Before proof

- [ ] Operator container health ok
- [ ] Dashboard private (public root 404, no-key invoice request 401)
- [ ] Test2 gateway endpoint points only to operator invoice address, never cloud
- [ ] Gateway disabled until secrets exist
- [ ] Module flags operator-client, gateway, webhook on (boolean true), blocks checkout may stay off
- [ ] Recipient and operator collector addresses saved
- [ ] Secret constants present by presence/length check only, values never printed

## Funding gate

- [ ] Base Sepolia testnet only, no mainnet, no real money
- [ ] Fund only the new rotation wallet named by the operator lead
- [ ] At least 0.01 test ether and at least 10 test USDC
- [ ] Never fund the old burned wallet
- [ ] Never share a private key or seed phrase with a faucet
- [ ] Nobody pays anyone for test coins

## Payment proof steps

- [ ] Create invoice through test2 checkout
- [ ] Pay exact amount from test wallet
- [ ] Record invoice id, deposit address, payment transaction hash, sweep transaction hash
- [ ] Check split amounts add up exactly (merchant net + operator fee + platform fee = paid total)
- [ ] Check webhook received once, signature valid, replay rejected
- [ ] Check invoice state reaches its final paid/swept state exactly once

## Admin visual proof

- [ ] Screenshots mobile and desktop, light and dark, hard-refreshed
- [ ] Pages: operator dashboard, invoice list, invoice detail, test2 checkout, test2 order confirmation
- [ ] No overflow, no secret value visible in any screenshot

## Stop conditions

- [ ] Stop and report, do not retry blindly, if health fails
- [ ] Stop and report, do not retry blindly, if any secret value appears in output
- [ ] Stop and report, do not retry blindly, if amounts do not add up
- [ ] Stop and report, do not retry blindly, if webhook fires twice
- [ ] Stop and report, do not retry blindly, if funding is missing

Status: preparation only. Proof is not done until every box is checked with evidence.
