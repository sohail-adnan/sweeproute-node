#!/usr/bin/env node
/* C18 probe (issue #122): exact calldata vectors, uint256 decode, claim
 * gate states, warning text, and a mocked EIP-1193 claim flow including
 * wrong-wallet, wrong-chain and still-blacklisted failure leaving funds
 * in escrow. The logic under test is the typed port at
 * web/src/lib/escrow.ts; the CI step compiles it and passes the output
 * path: node scripts/escrow_claim_probe.mjs /tmp/escrow-probe/escrow.js */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const modulePath = process.argv[2];
if (!modulePath) {
  console.error("usage: node scripts/escrow_claim_probe.mjs <compiled escrow module>");
  process.exit(1);
}
const E = await import(pathToFileURL(modulePath).href);

const BEN = "0x1111111111111111111111111111111111111111";
const NEW = "0x2222222222222222222222222222222222222222";
const FACTORY = "0x3333333333333333333333333333333333333333";

// Exact calldata vectors (selectors keccak256-derived, cross-checked in
// src/escrow.rs test_escrow_calldata_exact_vectors).
assert.equal(E.encodeClaimEscrow(NEW),
  "0xf9b0631e0000000000000000000000002222222222222222222222222222222222222222");
assert.equal(E.encodePendingEscrow(BEN),
  "0x6d5ddf710000000000000000000000001111111111111111111111111111111111111111");
assert.equal(E.decodeUint256("0x0000000000000000000000000000000000000000000000000000000002d4cae0"),
  "47500000");
assert.equal(E.decodeUint256("0x0"), "0");
assert.throws(() => E.encodeClaimEscrow("0x1234"), /invalid address/);
assert.throws(() => E.decodeUint256("0xzz"), /invalid uint256/);

// Warning must say old wallet only + dashboard change alone moves nothing.
assert.match(E.WARNING, /OLD beneficiary wallet/);
assert.match(E.WARNING, /does NOT move escrow/);
// The ported module is pure logic: no unsafe DOM sinks in its source.
// The panel-rendering assertions that used to run here (the vanilla
// app.js "Escrowed Funds" panel carrying the warning) port with the
// Escrow page in migration packet F2; the warning text itself is
// asserted above against the module the page will render.
const src = readFileSync(new URL("../web/src/lib/escrow.ts", import.meta.url), "utf8");
assert.ok(!/innerHTML|outerHTML|document\.write/.test(src), "unsafe DOM sink in escrow.ts");

// Claim gate states.
const base = { beneficiary: BEN, factory: FACTORY, chainId: 84532, pending: "47500000", to: NEW };
assert.equal(E.claimGate({ ...base, connected: BEN, connectedChainId: 84532 }).ok, true);
assert.match(E.claimGate({ ...base, pending: "0" }).reason, /no escrowed funds/);
assert.match(E.claimGate({ ...base, pending: null }).reason, /unavailable/);
assert.match(E.claimGate({ ...base, pending: null, rpcConfigured: true }).reason, /RPC read failed/);
assert.equal(E.unavailableReason({ rpcConfigured: false }), "no RPC configured");
assert.match(E.unavailableReason({ rpcConfigured: true }), /RPC read failed/);
assert.match(E.claimGate({ ...base, connected: NEW }).reason, /not the old beneficiary/);
assert.match(E.claimGate({ ...base, connected: BEN, connectedChainId: 56 }).reason, /wrong chain/);
assert.match(E.claimGate({ ...base, to: FACTORY }).reason, /cannot be the factory/);
assert.match(E.claimGate({ ...base, to: "0x0000000000000000000000000000000000000000" }).reason, /zero address/);

// Mocked EIP-1193 flow.
function mockWallet({
  account = BEN, chain = 84532, pendingHex = "0x2d4cae0",
  pendingFails = false, simFails = false,
} = {}) {
  const calls = [];
  return {
    calls,
    async request({ method, params }) {
      calls.push({ method, params });
      if (method === "eth_requestAccounts") return [account];
      if (method === "wallet_switchEthereumChain") return null;
      if (method === "eth_chainId") return "0x" + chain.toString(16);
      if (method === "eth_call" && params[0].data.startsWith(E.PENDING_SELECTOR)) {
        if (pendingFails) throw new Error("RPC unavailable");
        return pendingHex;
      }
      if (method === "eth_call" && params[0].data.startsWith(E.CLAIM_SELECTOR)) {
        if (simFails) throw new Error("execution reverted: blacklisted");
        return "0x2d4cae0";
      }
      if (method === "eth_sendTransaction") return "0x" + "ab".repeat(32);
      if (method === "eth_getTransactionReceipt") return { status: "0x1" };
      throw new Error("unexpected method " + method);
    },
  };
}
const row = { ...base };
const deps = (ethereum) => ({ ethereum, chainMeta: {}, sleep: async () => {} });

// Happy path: old wallet claims to new wallet; tx targets factory with exact calldata.
{
  const w = mockWallet();
  const { txHash } = await E.claimWithWallet(row, NEW, deps(w));
  assert.match(txHash, /^0x[0-9a-f]{64}$/);
  const send = w.calls.find((c) => c.method === "eth_sendTransaction");
  assert.equal(send.params[0].from, BEN);
  assert.equal(send.params[0].to, FACTORY);
  assert.equal(send.params[0].data, E.encodeClaimEscrow(NEW));
  const receipt = await E.waitReceipt(w, txHash, deps(w));
  assert.equal(receipt.status, "0x1");
}
// Wrong connected wallet: blocked before any send.
{
  const w = mockWallet({ account: NEW });
  await assert.rejects(() => E.claimWithWallet(row, NEW, deps(w)), /not the old beneficiary/);
  assert.ok(!w.calls.some((c) => c.method === "eth_sendTransaction"));
  assert.ok(!w.calls.some((c) => c.method === "eth_call"));
}
// Wrong chain after switch is rejected before reading or sending a claim.
{
  const w = mockWallet({ chain: 56 });
  await assert.rejects(() => E.claimWithWallet(row, NEW, deps(w)), /wrong chain/);
  assert.ok(!w.calls.some((c) => c.method === "eth_sendTransaction"));
  assert.ok(!w.calls.some((c) => c.method === "eth_call"));
}
// Zero escrow on fresh read: blocked.
{
  const w = mockWallet({ pendingHex: "0x0" });
  await assert.rejects(() => E.claimWithWallet(row, NEW, deps(w)), /no escrowed funds/);
  assert.ok(!w.calls.some((c) => c.method === "eth_sendTransaction"));
}
// Unavailable fresh RPC read is not treated as zero or a successful claim.
{
  const w = mockWallet({ pendingFails: true });
  await assert.rejects(() => E.claimWithWallet(row, NEW, deps(w)), /RPC unavailable/);
  assert.ok(!w.calls.some((c) => c.method === "eth_sendTransaction"));
}
// Still-blacklisted destination: simulation reverts, no tx sent, funds stay.
{
  const w = mockWallet({ simFails: true });
  await assert.rejects(() => E.claimWithWallet(row, BEN, deps(w)), /Funds stay in escrow/);
  assert.ok(!w.calls.some((c) => c.method === "eth_sendTransaction"));
}

// The dashboard-row rendering assertions that used to run here
// (zero/unavailable balances disabled, absent RPC vs failed RPC read
// distinguished in the button title) tested escrow.js's refresh(),
// the DOM half of the vanilla module. That half ports as the Escrow
// page component in migration packet F2, which restores these
// assertions as component tests against the ported page; the gate
// states they exercised are the claimGate states asserted above.
console.log("OK: escrow claim probe passed (vectors, gate, mocked EIP-1193 flow)");
