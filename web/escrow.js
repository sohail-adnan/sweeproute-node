"use strict";
/* Escrow claim module (issue #122, clause C18).
 * Non-custodial: this page never holds keys. The OLD beneficiary wallet
 * signs claimEscrow(to) through EIP-1193 and pays gas. Changing the
 * dashboard wallet alone does NOT move escrow; a new wallet receives funds
 * only if the old wallet claims to it.
 * Hand-rolled ABI encoding is limited to two fixed single-address calls
 * because the embedded SPA has no build step and CSP is script-src 'self'
 * (no CDN library); exact calldata vectors are asserted in
 * scripts/escrow_claim_probe.mjs and src/escrow.rs. */
(function (global) {
  const CLAIM_SELECTOR = "0xf9b0631e"; // claimEscrow(address)
  const PENDING_SELECTOR = "0x6d5ddf71"; // pendingEscrow(address)
  const ZERO = "0x0000000000000000000000000000000000000000";
  const WARNING =
    "Escrow is tied to the OLD beneficiary wallet. Only that old wallet can sign the claim. " +
    "Changing the dashboard wallet alone does NOT move escrow. A new wallet receives the funds " +
    "only if the old wallet claims to it.";

  function isAddress(a) {
    return /^0x[0-9a-fA-F]{40}$/.test(String(a || "").trim());
  }
  function sameAddress(a, b) {
    return isAddress(a) && isAddress(b) &&
      String(a).trim().toLowerCase() === String(b).trim().toLowerCase();
  }
  function encodeAddressCall(selector, addr) {
    if (!isAddress(addr)) throw new Error("invalid address: " + addr);
    return selector + String(addr).trim().slice(2).toLowerCase().padStart(64, "0");
  }
  function encodeClaimEscrow(to) { return encodeAddressCall(CLAIM_SELECTOR, to); }
  function encodePendingEscrow(beneficiary) {
    return encodeAddressCall(PENDING_SELECTOR, beneficiary);
  }
  function decodeUint256(hex) {
    const clean = String(hex || "").trim().replace(/^0x/i, "");
    if (!clean || clean.length > 64 || !/^[0-9a-fA-F]+$/.test(clean)) {
      throw new Error("invalid uint256 return data");
    }
    return BigInt("0x" + clean).toString(10);
  }

  function unavailableReason(row) {
    return row.rpcConfigured
      ? "configured RPC read failed or reported the wrong chain"
      : "no RPC configured";
  }

  /* Pure claim gate, asserted by the probe. Returns {ok, reason}. */
  function claimGate(g) {
    if (!g || !isAddress(g.beneficiary)) return { ok: false, reason: "invalid beneficiary" };
    if (g.pending === null || g.pending === undefined) {
      return { ok: false, reason: "escrow balance unavailable (" + unavailableReason(g) + ")" };
    }
    let pending;
    try { pending = BigInt(String(g.pending)); } catch { return { ok: false, reason: "invalid escrow balance" }; }
    if (pending <= 0n) return { ok: false, reason: "no escrowed funds" };
    if (!isAddress(g.to)) return { ok: false, reason: "destination is not a valid address" };
    if (sameAddress(g.to, ZERO)) return { ok: false, reason: "destination cannot be the zero address" };
    if (isAddress(g.factory) && sameAddress(g.to, g.factory)) {
      return { ok: false, reason: "destination cannot be the factory" };
    }
    if (g.connected && !sameAddress(g.connected, g.beneficiary)) {
      return { ok: false, reason: "connected wallet is not the old beneficiary wallet; only the old wallet can claim" };
    }
    if (g.connectedChainId !== null && g.connectedChainId !== undefined &&
        Number(g.connectedChainId) !== Number(g.chainId)) {
      return { ok: false, reason: "wrong chain: switch to chain " + g.chainId };
    }
    return { ok: true, reason: "" };
  }

  async function claimWithWallet(row, to, deps) {
    const eth = deps.ethereum;
    if (!eth || typeof eth.request !== "function") {
      throw new Error("No browser wallet detected. Open this dashboard in a wallet browser to claim.");
    }
    const accounts = await eth.request({ method: "eth_requestAccounts" });
    const from = accounts && accounts[0];
    if (!from) throw new Error("No wallet account selected");
    let gate = claimGate({ ...row, to, connected: from, connectedChainId: null });
    if (!gate.ok) throw new Error(gate.reason);
    const chainHex = "0x" + Number(row.chainId).toString(16);
    try {
      await eth.request({ method: "wallet_switchEthereumChain", params: [{ chainId: chainHex }] });
    } catch (swErr) {
      const meta = deps.chainMeta && deps.chainMeta[Number(row.chainId)];
      if (swErr && swErr.code === 4902 && meta) {
        await eth.request({
          method: "wallet_addEthereumChain",
          params: [{
            chainId: chainHex, chainName: meta.name, rpcUrls: [meta.rpc],
            nativeCurrency: meta.currency,
            blockExplorerUrls: [String(meta.explorer).replace(/tx\/$/, "")],
          }],
        });
      } else { throw swErr; }
    }
    const currentChain = parseInt(await eth.request({ method: "eth_chainId" }), 16);
    gate = claimGate({ ...row, to, connected: from, connectedChainId: currentChain });
    if (!gate.ok) throw new Error(gate.reason);
    // Fresh balance + simulation: a still-blacklisted destination reverts
    // here, before gas is spent, and funds stay in escrow.
    const fresh = decodeUint256(await eth.request({
      method: "eth_call",
      params: [{ to: row.factory, data: encodePendingEscrow(row.beneficiary) }, "latest"],
    }));
    gate = claimGate({ ...row, pending: fresh, to, connected: from, connectedChainId: currentChain });
    if (!gate.ok) throw new Error(gate.reason);
    try {
      await eth.request({
        method: "eth_call",
        params: [{ from, to: row.factory, data: encodeClaimEscrow(to) }, "latest"],
      });
    } catch (simErr) {
      throw new Error(
        "Claim would fail (destination may still be blacklisted). Funds stay in escrow; " +
        "try a clean destination address. " + (simErr && simErr.message ? simErr.message : simErr));
    }
    const txHash = await eth.request({
      method: "eth_sendTransaction",
      params: [{ from, to: row.factory, data: encodeClaimEscrow(to), value: "0x0" }],
    });
    return { txHash, from };
  }

  async function waitReceipt(ethereum, txHash, deps) {
    const sleep = (deps && deps.sleep) || ((ms) => new Promise((r) => setTimeout(r, ms)));
    for (let i = 0; i < 60; i++) {
      const receipt = await ethereum.request({
        method: "eth_getTransactionReceipt", params: [txHash],
      });
      if (receipt) return receipt;
      await sleep(3000);
    }
    return null; // still pending; caller says so, never claims success
  }

  /* Dashboard rendering. deps: {api, el, clear, formatTokenUnits, chainMeta, ethereum} */
  async function refresh(deps) {
    const list = document.getElementById("escrow-list");
    const msg = document.getElementById("escrow-msg");
    if (!list) return;
    const { el, clear } = deps;
    let data;
    try {
      data = await deps.api("/api/escrow");
    } catch (err) {
      clear(list);
      list.textContent = "Escrow unavailable: " + err.message;
      return;
    }
    clear(list);
    const rows = data.rows || [];
    if (!rows.length) {
      list.textContent = "No beneficiary wallets yet. Create a project first.";
      return;
    }
    rows.forEach((row) => {
      const chainName = (deps.chainMeta[row.chainId] || {}).name || ("Chain " + row.chainId);
      const amountText = row.pending === null || row.pending === undefined
        ? "unavailable (" + unavailableReason(row) + ")"
        : deps.formatTokenUnits(row.pending, row.tokenDecimals) + " " + row.tokenSymbol +
          " (" + row.pending + " smallest units)";
      const dest = el("input", {
        type: "text", class: "mono", value: row.beneficiary,
        "aria-label": "Claim destination wallet",
      });
      dest.value = row.beneficiary; // default: current dashboard wallet
      const btn = el("button", {
        type: "button", class: "btn btn-primary btn-sm", text: "Claim escrowed funds",
      });
      const gate = claimGate({ ...row, to: row.beneficiary, connected: null, connectedChainId: null });
      btn.disabled = !gate.ok;
      if (!gate.ok) btn.title = gate.reason;
      btn.addEventListener("click", async () => {
        btn.disabled = true;
        msg.textContent = "Connecting old beneficiary wallet…";
        try {
          const { txHash } = await claimWithWallet(row, dest.value.trim(), deps);
          msg.textContent = "Claim sent, waiting for confirmation… Tx: " + txHash;
          const receipt = await waitReceipt(deps.ethereum, txHash, deps);
          if (!receipt) {
            msg.textContent = "Claim still pending. Tx: " + txHash + " — check the explorer, then refresh.";
          } else if (receipt.status === "0x1") {
            msg.textContent = "Claim confirmed. Tx: " + txHash;
            await refresh(deps);
            return;
          } else {
            msg.textContent = "Claim transaction failed on-chain. Funds stay in escrow; " +
              "try a clean destination address. Tx: " + txHash;
          }
        } catch (err) {
          msg.textContent = err && err.message ? err.message : String(err);
        }
        btn.disabled = false;
      });
      list.appendChild(el("div", { class: "list-row" }, [
        el("div", {}, [
          el("strong", { text: chainName + " · " + row.label }),
          el("div", { class: "muted small mono wrap", text: "Beneficiary (old wallet): " + row.beneficiary }),
          el("div", { class: "muted small mono wrap", text: "Factory: " + row.factory }),
          el("div", { class: "small", text: "Escrowed: " + amountText }),
          el("label", { class: "small" }, ["Destination wallet (editable)", dest]),
        ]),
        btn,
      ]));
    });
  }

  const api = {
    CLAIM_SELECTOR, PENDING_SELECTOR, WARNING, isAddress, sameAddress,
    encodeClaimEscrow, encodePendingEscrow, decodeUint256, unavailableReason, claimGate,
    claimWithWallet, waitReceipt, refresh,
  };
  global.SweepRouteEscrow = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
