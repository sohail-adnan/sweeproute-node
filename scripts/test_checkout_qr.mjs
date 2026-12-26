#!/usr/bin/env node
// Real CI decode-back probe for checkout QR & wallet-pay safety (Node #8 / C17.E1).
// Loads web/qr.js and extracts real helpers from web/app.js, then independently decodes
// the generated ISO/IEC 18004 QR matrix back into UTF-8 bytes to verify exact EIP-681 URI parity.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const qr = require(path.resolve("web/qr.js"));

// Alignment centers table (ISO/IEC 18004) for Versions 1..10
const ALIGN_CENTERS = {
  1: [],
  2: [6, 18],
  3: [6, 22],
  4: [6, 26],
  5: [6, 30],
  6: [6, 34],
  7: [6, 22, 38],
  8: [6, 24, 42],
  9: [6, 26, 46],
  10: [6, 28, 50],
};

function isFunctionModule(ver, size, r, c) {
  // Finder + separator (top-left, top-right, bottom-left)
  if (r <= 8 && c <= 8) return true;
  if (r <= 8 && c >= size - 8) return true;
  if (r >= size - 8 && c <= 8) return true;
  // Timing patterns
  if (r === 6 || c === 6) return true;
  // Version info (V7+)
  if (ver >= 7) {
    if (r < 6 && c >= size - 11) return true;
    if (c < 6 && r >= size - 11) return true;
  }
  // Alignment patterns
  const centers = ALIGN_CENTERS[ver] || [];
  for (const cr of centers) {
    for (const cc of centers) {
      if ((cr === 6 && cc === 6) || (cr === 6 && cc === centers[centers.length - 1]) || (cr === centers[centers.length - 1] && cc === 6)) {
        continue;
      }
      if (Math.abs(r - cr) <= 2 && Math.abs(c - cc) <= 2) return true;
    }
  }
  return false;
}

function maskBit(mask, r, c) {
  switch (mask) {
    case 0: return (r + c) % 2 === 0;
    case 1: return r % 2 === 0;
    case 2: return c % 3 === 0;
    case 3: return (r + c) % 3 === 0;
    case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    case 7: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
    default: throw new Error(`invalid mask ${mask}`);
  }
}

// ISO/IEC 18004 EC Level M data block lengths per version (1..9)
const EC_M_BLOCKS = {
  1: [16],
  2: [28],
  3: [44],
  4: [32, 32],
  5: [43, 43],
  6: [27, 27, 27, 27],
  7: [31, 31, 31, 31],
  8: [38, 38, 39, 39],
  9: [36, 36, 36, 37, 37],
};

function decodeQrMatrix(m) {
  const size = m.length;
  const ver = (size - 17) / 4;
  assert.ok(Number.isInteger(ver) && ver >= 1 && ver <= 9, `unsupported QR version ${ver} (size ${size})`);

  // Read top-left 15-bit format info and unmask with 0x5412
  let fmt = 0;
  for (let i = 0; i <= 5; i++) fmt = (fmt << 1) | m[8][i];
  fmt = (fmt << 1) | m[8][7];
  fmt = (fmt << 1) | m[8][8];
  fmt = (fmt << 1) | m[7][8];
  for (let i = 5; i >= 0; i--) fmt = (fmt << 1) | m[i][8];
  const unmaskedFmt = fmt ^ 0x5412;
  const ecLevel = (unmaskedFmt >>> 13) & 0x3;
  assert.equal(ecLevel, 0b00, `expected EC level M (00), got ${ecLevel.toString(2)}`);
  const mask = (unmaskedFmt >>> 10) & 0x7;

  // Read zig-zag data bits (skipping column 6 and function patterns)
  const rawBits = [];
  let up = true;
  for (let col = size - 1; col >= 1; col -= 2) {
    if (col === 6) col--;
    for (let i = 0; i < size; i++) {
      const r = up ? size - 1 - i : i;
      for (const c of [col, col - 1]) {
        if (isFunctionModule(ver, size, r, c)) continue;
        rawBits.push(m[r][c] ^ (maskBit(mask, r, c) ? 1 : 0));
      }
    }
    up = !up;
  }

  // Group into interleaved codewords and de-interleave per ISO/IEC 18004 EC-M block spec
  const cw = [];
  for (let i = 0; i + 7 < rawBits.length; i += 8) {
    let b = 0;
    for (let j = 0; j < 8; j++) b = (b << 1) | rawBits[i + j];
    cw.push(b);
  }
  const blockLens = EC_M_BLOCKS[ver];
  const blocks = blockLens.map(() => []);
  let cursor = 0;
  const maxD = Math.max(...blockLens);
  for (let col = 0; col < maxD; col++) {
    for (let bi = 0; bi < blockLens.length; bi++) {
      if (col < blockLens[bi]) blocks[bi].push(cw[cursor++]);
    }
  }
  const dataBytes = blocks.flat();
  const bits = [];
  for (const byte of dataBytes) {
    for (let j = 7; j >= 0; j--) bits.push((byte >>> j) & 1);
  }

  let pos = 0;
  const readBits = (n) => {
    let v = 0;
    for (let i = 0; i < n; i++) v = (v << 1) | (bits[pos++] || 0);
    return v;
  };
  const mode = readBits(4);
  assert.equal(mode, 0b0100, `expected byte mode (0100), got ${mode.toString(2)}`);
  const byteLen = readBits(8);
  const out = new Uint8Array(byteLen);
  for (let i = 0; i < byteLen; i++) out[i] = readBits(8);
  return new TextDecoder("utf-8", { fatal: true }).decode(out);
}

// Extract and verify real functions directly from web/app.js
const appSrc = fs.readFileSync(path.resolve("web/app.js"), "utf8");
assert.match(appSrc, /let\s+checkoutQrMode\s*=\s*"uri"\s*;/, "checkoutQrMode MUST default to 'uri' (EIP-681)");
assert.doesNotMatch(appSrc, /let\s+checkoutQrMode\s*=\s*"address"\s*;/, "address-only MUST NOT be default");
assert.match(appSrc, /encodeErc20Transfer\(payment\.depositAddress,\s*remainingAmt\)/, "wallet pay MUST send remainingAmt");
assert.doesNotMatch(appSrc, /encodeErc20Transfer\(payment\.depositAddress,\s*payment\.expectedAmount\)/, "wallet pay MUST NOT send full expectedAmount");

const fnBlock = appSrc.match(
  /function computeRemainingAmount[\s\S]*?function encodeErc20Transfer[\s\S]*?\n\}/
);
assert.ok(fnBlock, "could not extract checkout helper functions from web/app.js");
const ctx = vm.createContext({ BigInt });
vm.runInContext(fnBlock[0], ctx);

// 1. Base USDC 6-dec unpaid
const pUnpaid = {
  chainId: 8453,
  tokenAddress: "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
  depositAddress: "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB",
  expectedAmount: "50000000",
  receivedAmount: "0",
  status: "pending",
};
assert.equal(ctx.isPaymentPayable(pUnpaid), true);
const u1 = ctx.buildEip681Uri(pUnpaid);
assert.equal(u1, `ethereum:${pUnpaid.tokenAddress}@8453/transfer?address=${pUnpaid.depositAddress}&uint256=50000000`);
assert.equal(decodeQrMatrix(qr.encodeQR(u1)), u1);

// 2. Base USDC 6-dec partial payment (must encode REMAINING = 30000000, NOT 50000000!)
const pPartial = { ...pUnpaid, receivedAmount: "20000000", status: "scanning" };
assert.equal(ctx.isPaymentPayable(pPartial), true);
assert.equal(ctx.computeRemainingAmount(pPartial), "30000000");
const u2 = ctx.buildEip681Uri(pPartial);
assert.equal(u2, `ethereum:${pPartial.tokenAddress}@8453/transfer?address=${pPartial.depositAddress}&uint256=30000000`);
assert.equal(decodeQrMatrix(qr.encodeQR(u2)), u2);
assert.equal(
  ctx.encodeErc20Transfer(pPartial.depositAddress, ctx.computeRemainingAmount(pPartial)),
  `0xa9059cbb000000000000000000000000886720a23db65b9bb1bc49e7cc6096f024cb97ab${(30000000n).toString(16).padStart(64, "0")}`
);

// 3. BSC USDT 18-dec partial payment
const pBsc = {
  chainId: 56,
  tokenAddress: "0x55d398326f99059fF775485246999027B3197955",
  depositAddress: "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB",
  expectedAmount: "50000000000000000000",
  receivedAmount: "12500000000000000000",
  status: "scanning",
};
const u3 = ctx.buildEip681Uri(pBsc);
assert.equal(u3, `ethereum:${pBsc.tokenAddress}@56/transfer?address=${pBsc.depositAddress}&uint256=37500000000000000000`);
assert.equal(decodeQrMatrix(qr.encodeQR(u3)), u3);

// 4. Complete / expired / overpaid / client-side-past-expiresAt states MUST NOT be payable
assert.equal(ctx.isPaymentPayable({ ...pUnpaid, status: "complete", receivedAmount: "50000000" }), false);
assert.equal(ctx.isPaymentPayable({ ...pUnpaid, status: "confirmed", receivedAmount: "50000000" }), false);
assert.equal(ctx.isPaymentPayable({ ...pUnpaid, status: "swept", receivedAmount: "50000000" }), false);
assert.equal(ctx.isPaymentPayable({ ...pUnpaid, status: "expired" }), false);
assert.equal(ctx.isPaymentPayable({ ...pUnpaid, status: "pending", receivedAmount: "50000000" }), false);
assert.equal(
  ctx.isPaymentPayable({ ...pUnpaid, status: "pending", expiresAt: new Date(Date.now() - 1000).toISOString() }),
  false,
  "pending invoice with past expiresAt MUST NOT be payable client-side"
);
assert.equal(
  ctx.isPaymentPayable({ ...pUnpaid, status: "pending", expiresAt: new Date(Date.now() + 60_000).toISOString() }),
  true
);

// 5. Behavioural test: execute disableClosedCheckout from web/app.js against mock DOM elements.
const dceMatch = appSrc.match(/const disableClosedCheckout = \([\s\S]*?\n  \};/);
assert.ok(dceMatch, "could not extract disableClosedCheckout from web/app.js");
let clearedCanvas = false;
const mkBtn = () => ({ disabled: false, textContent: "Active", onclick: () => { throw new Error("must not fire"); } });
const mockWallet = mkBtn();
const mockCopy = mkBtn();
const mockAddr = mkBtn();
const mockUri = mkBtn();
const mockWarn = { textContent: "" };
const mockCanvas = {
  width: 220,
  height: 220,
  getContext: () => ({ clearRect: (x, y, w, h) => { clearedCanvas = (x === 0 && y === 0 && w === 220 && h === 220); } }),
};
const dceCtx = vm.createContext({
  walletBtn: mockWallet,
  copyBtn: mockCopy,
  addrBtn: mockAddr,
  uriBtn: mockUri,
  coQrCanvas: mockCanvas,
  warnEl: mockWarn,
});
vm.runInContext(`${dceMatch[0]}\ndisableClosedCheckout("Invoice expired.");`, dceCtx);
assert.equal(mockWallet.disabled, true, "walletBtn must be disabled");
assert.equal(mockCopy.disabled, true, "copyBtn must be disabled");
assert.equal(mockAddr.disabled, true, "addrBtn must be disabled");
assert.equal(mockUri.disabled, true, "uriBtn must be disabled");
assert.equal(mockWallet.onclick, null, "walletBtn.onclick must be cleared");
assert.equal(mockCopy.onclick, null, "copyBtn.onclick must be cleared");
assert.equal(mockAddr.onclick, null, "addrBtn.onclick must be cleared");
assert.equal(mockUri.onclick, null, "uriBtn.onclick must be cleared");
assert.equal(clearedCanvas, true, "QR canvas must be cleared on close/expiry");
assert.match(appSrc, /if\s*\(rem\s*<=\s*0\)\s*\{[\s\S]*?disableClosedCheckout\(/, "countdown <= 0 MUST invoke disableClosedCheckout");

console.log("[PASS] ci_checkout_qr_decode_probe (C17.E1: 3 EIP-681 URIs decoded back byte-for-byte; behavioural close/expiry clears all 4 controls & QR canvas)");
