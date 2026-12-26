const API = "";

function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = String(v);
    else if (k === "href") {
      // Allow only same-origin relative paths or http/https URLs.
      const s = String(v);
      if (s.startsWith("/") || s.startsWith("#") || s.startsWith("https://") || s.startsWith("http://")) {
        node.setAttribute("href", s);
      }
    } else if (k.startsWith("on") && typeof v === "function") {
      node.addEventListener(k.slice(2), v);
    } else {
      node.setAttribute(k, String(v));
    }
  }
  for (const child of children) {
    if (child === null || child === undefined) continue;
    node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
  }
  return node;
}

function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

function show(id) {
  if (id !== "view-checkout" && typeof stopCheckoutTimers === "function") {
    stopCheckoutTimers();
  }
  ["view-setup", "view-login", "view-checkout", "view-dashboard"].forEach((v) => {
    document.getElementById(v).classList.toggle("hidden", v !== id);
  });
  document.getElementById("logout-btn").classList.toggle("hidden", id !== "view-dashboard");
}

async function api(path, opts = {}, retried = false) {
  const headers = { "Content-Type": "application/json", ...(opts.headers || {}) };
  const resp = await fetch(API + path, { credentials: "same-origin", ...opts, headers });
  const data = await resp.json().catch(() => ({}));
  if (resp.status === 401 && !retried && !path.startsWith("/api/auth/")) {
    // Access token expired: rotate the HttpOnly refresh cookie once, retry.
    const refreshed = await fetch(API + "/api/auth/refresh", {
      method: "POST", credentials: "same-origin",
      headers: { "Content-Type": "application/json" }, body: "{}",
    }).catch(() => null);
    if (refreshed && refreshed.ok) return api(path, opts, true);
  }
  if (!resp.ok) throw new Error(data.error || `HTTP ${resp.status}`);
  return data;
}

async function refreshBadges() {
  try {
    const h = await api("/health");
    const hp = document.getElementById("health-pill");
    hp.textContent = `PG: ${h.postgres ? "ok" : "off"}`;
    hp.className = "pill " + (h.postgres ? "pill-ok" : "pill-warn");
  } catch {
    const hp = document.getElementById("health-pill");
    hp.textContent = "Node unavailable";
    hp.className = "pill pill-warn";
  }
  try {
    const c = await api("/api/cloud/status");
    const cp = document.getElementById("cloud-pill");
    cp.textContent = `Cloud: ${c.healthy ? "connected" : c.mode}`;
    cp.className = "pill " + (c.healthy ? "pill-ok" : "pill-warn");
  } catch {}
}

function badgeClassForStatus(status) {
  const s = String(status || "").toLowerCase();
  if (s === "confirmed" || s === "swept" || s === "live" || s === "completed") return "badge badge-ok";
  if (s === "failed" || s === "failed_requeued" || s === "expired" || s === "cancelled") return "badge badge-err";
  return "badge badge-pending";
}

const CHAIN_META = {
  8453: { name: "Base Mainnet", rpc: "https://mainnet.base.org", explorer: "https://basescan.org/tx/", currency: { name: "ETH", symbol: "ETH", decimals: 18 } },
  84532: { name: "Base Sepolia", rpc: "https://sepolia.base.org", explorer: "https://sepolia.basescan.org/tx/", currency: { name: "ETH", symbol: "ETH", decimals: 18 } },
  56: { name: "BNB Smart Chain", rpc: "https://bsc-dataseed.binance.org", explorer: "https://bscscan.com/tx/", currency: { name: "BNB", symbol: "BNB", decimals: 18 } },
  97: { name: "BSC Testnet", rpc: "https://data-seed-prebsc-1-s1.binance.org:8545", explorer: "https://testnet.bscscan.com/tx/", currency: { name: "tBNB", symbol: "tBNB", decimals: 18 } },
};
const ALLOWLISTED_CHAIN_TOKENS = {
  8453: "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913",
  84532: "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913",
  56: "0x55d398326f99059ff775485246999027b3197955",
};

function formatTokenUnits(rawStr, decimals) {
  if (typeof rawStr !== "string" || !/^\d+$/.test(rawStr)) return "Unavailable";
  if (decimals === null || decimals === undefined || !/^\d+$/.test(String(decimals))) return "Unavailable";
  const dec = Number(decimals);
  if (!Number.isSafeInteger(dec) || dec < 0) return "Unavailable";
  const val = BigInt(rawStr);
  if (dec === 0) return val.toString();
  const s = val.toString().padStart(dec + 1, "0");
  const intPart = s.slice(0, s.length - dec);
  let fracPart = s.slice(s.length - dec).replace(/0+$/, "");
  if (fracPart.length < 2) fracPart = fracPart.padEnd(2, "0");
  return `${intPart}.${fracPart}`;
}

function isPaymentPayable(payment) {
  const st = String(payment.status || "").toLowerCase();
  if (!["pending", "scanning", "confirming", "detected"].includes(st)) return false;
  if (typeof payment.remainingAmount !== "string" || !/^\d+$/.test(payment.remainingAmount)) return false;
  if (BigInt(payment.remainingAmount) <= 0n) return false;
  if (!/^0x[0-9a-fA-F]{40}$/.test(String(payment.tokenAddress || "")) ||
      !/^0x[0-9a-fA-F]{40}$/.test(String(payment.depositAddress || ""))) return false;
  if (!Number.isSafeInteger(Number(payment.chainId)) || Number(payment.chainId) <= 0) return false;
  const allowedToken = ALLOWLISTED_CHAIN_TOKENS[Number(payment.chainId)];
  if (allowedToken && String(payment.tokenAddress).toLowerCase() !== allowedToken) return false;
  if (!payment.expiresAt) return false;
  const expMs = Date.parse(payment.expiresAt);
  return !Number.isNaN(expMs) && expMs > Date.now();
}

function encodeErc20Transfer(toAddr, amountStr) {
  if (!/^0x[0-9a-fA-F]{40}$/.test(String(toAddr || "")) ||
      typeof amountStr !== "string" || !/^\d+$/.test(amountStr)) {
    throw new Error("payment amount or token address is unavailable");
  }
  const cleanTo = String(toAddr || "").replace(/^0x/i, "").toLowerCase().padStart(64, "0");
  const amtHex = BigInt(amountStr).toString(16).padStart(64, "0");
  return `0xa9059cbb${cleanTo}${amtHex}`;
}

let checkoutPollTimer = null;
let checkoutCountdownTimer = null;
let checkoutQrMode = "uri";

function stopCheckoutTimers() {
  if (checkoutPollTimer) { clearInterval(checkoutPollTimer); checkoutPollTimer = null; }
  if (checkoutCountdownTimer) { clearInterval(checkoutCountdownTimer); checkoutCountdownTimer = null; }
}

function renderCheckoutQr(payment) {
  const img = document.getElementById("co-qr");
  const addrBtn = document.getElementById("co-qr-mode-addr");
  const uriBtn = document.getElementById("co-qr-mode-uri");
  const warnEl = document.getElementById("co-qr-warning");
  const payable = isPaymentPayable(payment);
  addrBtn.className = "btn btn-sm " + (checkoutQrMode === "address" ? "btn-primary" : "btn-ghost");
  uriBtn.className = "btn btn-sm " + (checkoutQrMode === "uri" ? "btn-primary" : "btn-ghost");
  addrBtn.disabled = !payable;
  uriBtn.disabled = !payable;
  if (!payable) {
    img.removeAttribute("src");
    img.classList.add("hidden");
    if (warnEl) warnEl.textContent = "Invoice is closed, expired, or already paid. Do not send additional funds.";
    return;
  }
  img.classList.remove("hidden");
  img.src = `/api/checkout/${encodeURIComponent(payment.id)}/qr.svg?mode=${encodeURIComponent(checkoutQrMode)}`;
  if (warnEl) {
    warnEl.textContent = checkoutQrMode === "address"
      ? "Warning: Address-only QR omits token, chain ID, and remaining amount. Double-check all three in your wallet."
      : "Server-rendered QR encoding exact token, chain ID, and remaining amount (EIP-681).";
  }
}

async function payWithBrowserWallet(payment) {
  const msg = document.getElementById("co-msg");
  if (!isPaymentPayable(payment)) {
    msg.textContent = "Payment is already complete, expired, or has zero remaining balance.";
    return;
  }
  if (!window.ethereum || typeof window.ethereum.request !== "function") {
    msg.textContent = "No browser wallet detected. Scan the QR code or copy the address to pay from your wallet app.";
    return;
  }
  const chainIdNum = Number(payment.chainId);
  const chainHex = `0x${chainIdNum.toString(16)}`;
  const meta = CHAIN_META[chainIdNum];
  try {
    const accounts = await window.ethereum.request({ method: "eth_requestAccounts" });
    const from = accounts && accounts[0];
    if (!from) throw new Error("No wallet account selected");
    try {
      await window.ethereum.request({ method: "wallet_switchEthereumChain", params: [{ chainId: chainHex }] });
    } catch (swErr) {
      if (swErr && swErr.code === 4902 && meta) {
        await window.ethereum.request({
          method: "wallet_addEthereumChain",
          params: [{
            chainId: chainHex,
            chainName: meta.name,
            rpcUrls: [meta.rpc],
            nativeCurrency: meta.currency,
            blockExplorerUrls: [meta.explorer.replace(/tx\/$/, "")],
          }],
        });
      } else {
        throw swErr;
      }
    }
    const { payment: latestPayment } = await api(`/api/checkout/${encodeURIComponent(payment.id)}`);
    if (!isPaymentPayable(latestPayment)) {
      msg.textContent = "Invoice is closed, expired, or has no remaining balance. Do not send funds.";
      return;
    }
    if (Number(latestPayment.chainId) !== chainIdNum) {
      throw new Error("Invoice chain changed; reload checkout before paying.");
    }
    if (latestPayment.status !== payment.status ||
        latestPayment.remainingAmount !== payment.remainingAmount ||
        latestPayment.receivedAmount !== payment.receivedAmount ||
        latestPayment.expiresAt !== payment.expiresAt) {
      msg.textContent = "Invoice updated. Review the refreshed amount before paying.";
      await loadCheckout(payment.id);
      return;
    }
    const data = encodeErc20Transfer(latestPayment.depositAddress, latestPayment.remainingAmount);
    const txHash = await window.ethereum.request({
      method: "eth_sendTransaction",
      params: [{ from, to: latestPayment.tokenAddress, data, value: "0x0" }],
    });
    clear(msg);
    msg.appendChild(document.createTextNode("Sent! Tx: "));
    if (meta && /^0x[0-9a-fA-F]{64}$/.test(String(txHash))) {
      msg.appendChild(el("a", { href: `${meta.explorer}${txHash}`, target: "_blank", rel: "noopener noreferrer", text: txHash }));
    } else {
      msg.appendChild(el("code", { class: "mono", text: String(txHash) }));
    }
  } catch (err) {
    msg.textContent = `Wallet payment canceled or failed: ${err && err.message ? err.message : err}`;
  }
}

async function loadCheckout(id) {
  stopCheckoutTimers();
  show("view-checkout");
  const { payment } = await api(`/api/checkout/${encodeURIComponent(id)}`);
  const st = String(payment.status || "").toLowerCase();
  const coStatus = document.getElementById("co-status");
  coStatus.textContent = st ? st.toUpperCase() : "UNAVAILABLE";
  coStatus.className = badgeClassForStatus(st);

  document.getElementById("step-1").classList.toggle("active", st === "pending" || st === "scanning");
  document.getElementById("step-2").classList.toggle("active", st === "detected" || st === "confirming");
  document.getElementById("step-3").classList.toggle("active", st === "confirmed" || st === "complete" || st === "swept");

  const meta = CHAIN_META[Number(payment.chainId)];
  const dec = payment.tokenDecimals;
  const sym = typeof payment.tokenSymbol === "string" && payment.tokenSymbol
    ? payment.tokenSymbol
    : "Unavailable";
  const decimalsAvailable = formatTokenUnits("0", dec) !== "Unavailable";
  document.getElementById("co-order").textContent = payment.orderId || "Unavailable";
  document.getElementById("co-chain").textContent = meta
    ? `${meta.name} (${payment.chainId})`
    : (Number.isSafeInteger(Number(payment.chainId)) ? `Chain ID ${payment.chainId}` : "Unavailable");
  const remainingAmt = payment.remainingAmount;
  const formattedRemaining = formatTokenUnits(remainingAmt, dec);
  document.getElementById("co-amount").textContent =
    formattedRemaining === "Unavailable" || sym === "Unavailable"
    ? "Unavailable"
    : `${formattedRemaining} ${sym}`;
  document.getElementById("co-raw").textContent =
    decimalsAvailable &&
    typeof remainingAmt === "string" && /^\d+$/.test(remainingAmt) &&
    typeof payment.expectedAmount === "string" && /^\d+$/.test(payment.expectedAmount)
      ? `${remainingAmt} remaining / ${payment.expectedAmount} total (${dec} decimals)`
      : "Unavailable";
  const formattedReceived = formatTokenUnits(payment.receivedAmount, dec);
  document.getElementById("co-received").textContent =
    formattedReceived === "Unavailable" || sym === "Unavailable"
    ? "Unavailable"
    : `${formattedReceived} ${sym}`;
  document.getElementById("co-confs").textContent =
    typeof payment.confirmations === "number" && Number.isSafeInteger(payment.confirmations)
      ? String(payment.confirmations)
      : "Unavailable";
  document.getElementById("co-feemode").textContent = payment.feePayerMode || "Unavailable";
  document.getElementById("co-address").textContent = payment.depositAddress || "Unavailable";

  const copyBtn = document.getElementById("co-copy");
  const walletBtn = document.getElementById("co-wallet-pay");
  const addrBtn = document.getElementById("co-qr-mode-addr");
  const uriBtn = document.getElementById("co-qr-mode-uri");
  const disableClosedCheckout = (reason) => {
    walletBtn.disabled = true;
    walletBtn.textContent = "Payment Closed";
    walletBtn.onclick = null;
    copyBtn.disabled = true;
    copyBtn.onclick = null;
    addrBtn.disabled = true;
    addrBtn.onclick = null;
    uriBtn.disabled = true;
    uriBtn.onclick = null;
    const img = document.getElementById("co-qr");
    img.removeAttribute("src");
    img.classList.add("hidden");
    const warnEl = document.getElementById("co-qr-warning");
    if (warnEl) warnEl.textContent = reason || "Invoice is closed or expired. Do not send additional funds.";
  };
  renderCheckoutQr(payment);
  if (!isPaymentPayable(payment)) {
    disableClosedCheckout("Invoice is closed, expired, or already paid. Do not send additional funds.");
  } else {
    walletBtn.disabled = false;
    walletBtn.textContent = "Pay Remaining with Browser Wallet";
    copyBtn.disabled = false;
    addrBtn.onclick = () => { checkoutQrMode = "address"; renderCheckoutQr(payment); };
    uriBtn.onclick = () => { checkoutQrMode = "uri"; renderCheckoutQr(payment); };
    walletBtn.onclick = () => payWithBrowserWallet(payment);
    copyBtn.onclick = async () => {
      if (!isPaymentPayable(payment)) {
        disableClosedCheckout("Invoice expired. Do not send funds.");
        return;
      }
      await navigator.clipboard.writeText(payment.depositAddress || "");
      document.getElementById("co-msg").textContent = "Deposit address copied.";
    };
  }

  const cdEl = document.getElementById("co-countdown");
  const updateCountdown = () => {
    if (!payment.expiresAt) {
      cdEl.textContent = "Unavailable";
      disableClosedCheckout("Invoice expiry is unavailable. Do not send funds.");
      return;
    }
    const rem = Math.floor((Date.parse(payment.expiresAt) - Date.now()) / 1000);
    if (Number.isNaN(rem)) {
      cdEl.textContent = "Unavailable";
      disableClosedCheckout("Invoice expiry is unavailable. Do not send funds.");
      return;
    }
    if (rem <= 0) {
      cdEl.textContent = "Expired";
      if (st !== "complete" && st !== "confirmed" && st !== "swept") {
        coStatus.textContent = "EXPIRED";
        coStatus.className = badgeClassForStatus("expired");
      }
      disableClosedCheckout("Invoice expired. Do not send funds.");
      stopCheckoutTimers();
      return;
    }
    const mins = Math.floor(rem / 60);
    const secs = rem % 60;
    cdEl.textContent = `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  };
  updateCountdown();
  if (isPaymentPayable(payment)) {
    checkoutCountdownTimer = setInterval(updateCountdown, 1000);
  }

  if (st !== "complete" && st !== "confirmed" && st !== "swept" && st !== "expired") {
    checkoutPollTimer = setInterval(() => {
      if (location.hash === `#checkout/${id}`) loadCheckout(id).catch(() => {});
      else stopCheckoutTimers();
    }, 5000);
  }
}

function renderProjects(projects) {
  const sel = document.getElementById("pay-project");
  clear(sel);
  projects.forEach((p) => {
    sel.appendChild(el("option", { value: p.id, text: p.name }));
  });

  const list = document.getElementById("projects-list");
  clear(list);
  if (!projects.length) {
    list.textContent = "No projects yet.";
    return;
  }
  projects.forEach((p) => {
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: p.name }),
        el("div", { class: "muted small wrap", text: `${p.recipientAddress} · ${p.feePayerMode}` }),
      ]),
      el("span", { class: "badge badge-live", text: `${p.operatorFeeBps} bps op` }),
    ]));
  });
}

function renderPayments(payments) {
  const list = document.getElementById("payments-list");
  clear(list);
  if (!payments.length) {
    list.textContent = "No payments yet.";
    return;
  }
  payments.forEach((p) => {
    const amount = formatTokenUnits(p.expectedAmount, p.tokenDecimals);
    const symbol = typeof p.tokenSymbol === "string" && p.tokenSymbol
      ? p.tokenSymbol
      : "Unavailable";
    const chain = Number.isSafeInteger(Number(p.chainId))
      ? `Chain ${p.chainId}`
      : "Chain unavailable";
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: p.orderId }),
        el("div", { class: "muted small mono wrap", text: `${p.depositAddress || "Address unavailable"} · ${chain} (${amount} ${symbol})` }),
      ]),
      el("div", { class: "btn-row" }, [
        el("a", { href: `/#checkout/${encodeURIComponent(p.id)}`, class: "btn btn-ghost btn-sm", text: "Checkout" }),
        el("span", { class: badgeClassForStatus(p.status), text: p.status }),
      ]),
    ]));
  });
}

function renderSweeps(batches) {
  const list = document.getElementById("sweeps-list");
  clear(list);
  const msg = document.getElementById("sweep-msg");
  if (!batches.length) {
    list.textContent = "No sweep batches yet.";
    return;
  }
  batches.forEach((b) => {
    const actions = el("div", { class: "btn-row" });
    if (b.calldata) {
      actions.appendChild(el("button", {
        type: "button",
        class: "btn btn-ghost btn-sm",
        text: "Copy calldata",
        onclick: async () => {
          await navigator.clipboard.writeText(b.calldata);
          msg.textContent = `Copied sweepMany() calldata for batch ${b.id}`;
        },
      }));
    }
    if (b.status === "queued" || b.status === "pending_submission") {
      actions.appendChild(el("button", {
        type: "button",
        class: "btn btn-primary btn-sm",
        text: "Mark Submitted",
        onclick: async () => {
          const txHash = window.prompt("Enter submitted transaction hash (0x... 32 bytes):");
          if (!txHash) return;
          try {
            await api(`/api/sweeps/${encodeURIComponent(b.id)}/submitted`, {
              method: "POST",
              body: JSON.stringify({ txHash: txHash.trim() }),
            });
            msg.textContent = `Marked batch ${b.id} submitted.`;
            await loadDashboard();
          } catch (err) {
            msg.textContent = err.message;
          }
        },
      }));
    }
    if (b.status === "submitted" && b.txHash) {
      actions.appendChild(el("button", {
        type: "button",
        class: "btn btn-primary btn-sm",
        text: "Mark Confirmed",
        onclick: async () => {
          try {
            await api(`/api/sweeps/${encodeURIComponent(b.id)}/confirmed`, {
              method: "POST",
              body: JSON.stringify({ txHash: b.txHash }),
            });
            msg.textContent = `Marked batch ${b.id} confirmed.`;
            await loadDashboard();
          } catch (err) {
            msg.textContent = err.message;
          }
        },
      }));
    }
    if (b.status === "queued" || b.status === "pending_submission" || b.status === "submitted") {
      actions.appendChild(el("button", {
        type: "button",
        class: "btn btn-ghost btn-sm",
        text: "Requeue Failed",
        onclick: async () => {
          const reason = window.prompt("Failure reason (optional):", "reverted or dropped") || "";
          try {
            await api(`/api/sweeps/${encodeURIComponent(b.id)}/requeue`, {
              method: "POST",
              body: JSON.stringify({ reason }),
            });
            msg.textContent = `Requeued payments from batch ${b.id}.`;
            await loadDashboard();
          } catch (err) {
            msg.textContent = err.message;
          }
        },
      }));
    }
    actions.appendChild(el("span", { class: badgeClassForStatus(b.status), text: b.status }));

    const detail = `Chain ${b.chainId} · ${b.itemCount} items · gross ${b.totalGross}` + (b.txHash ? ` · tx ${b.txHash}` : "");
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: `Batch ${String(b.id).slice(0, 8)}...` }),
        el("div", { class: "muted small mono wrap", text: detail }),
      ]),
      actions,
    ]));
  });
}

function renderWatcher(chains) {
  const list = document.getElementById("watcher-list");
  clear(list);
  if (!chains.length) {
    list.textContent = "No chains configured.";
    return;
  }
  chains.forEach((c) => {
    const sealText = c.integrityVerified
      ? "Integrity OK"
      : `Unproven${c.integrityError ? `: ${c.integrityError}` : ""}`;
    const label = (c.rpcConfigured
      ? `Block ${c.lastProcessedBlock} · ${c.confirmationsRequired} confs` + (c.lastError ? ` · err: ${c.lastError}` : "")
      : "RPC not configured") + ` · ${sealText}`;
    const badgeClass = !c.integrityVerified
      ? "badge badge-err"
      : (c.rpcConfigured && !c.lastError ? "badge badge-live" : "badge badge-pending");
    const badgeText = !c.integrityVerified ? "Unproven" : (c.rpcConfigured ? "Active" : "Idle");
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: `Chain ${c.chainId}` }),
        el("div", { class: "muted small wrap", text: label }),
      ]),
      el("span", { class: badgeClass, text: badgeText }),
    ]));
  });
}

async function loadDashboard() {
  show("view-dashboard");
  const ov = await api("/api/overview");
  document.getElementById("st-mode").textContent = (ov.tenant?.mode || "—").toUpperCase();
  document.getElementById("st-projects").textContent =
    Number.isSafeInteger(ov.projectCount) && ov.projectCount >= 0 ? String(ov.projectCount) : "Unavailable";
  document.getElementById("st-payments").textContent =
    Number.isSafeInteger(ov.recentPaymentCount) && ov.recentPaymentCount >= 0
      ? String(ov.recentPaymentCount)
      : "Unavailable";

  const [{ projects }, { payments }, { batches }, { chains }] = await Promise.all([
    api("/api/projects"),
    api("/api/payments"),
    api("/api/sweeps"),
    api("/api/watcher/status"),
  ]);
  renderProjects(projects || []);
  renderPayments(payments || []);
  renderSweeps(batches || []);
  renderWatcher(chains || []);
  if (window.SweepRouteEscrow) {
    window.SweepRouteEscrow.refresh({
      api, el, clear, formatTokenUnits,
      chainMeta: CHAIN_META, ethereum: window.ethereum,
    }).catch(() => {});
  }
}

async function boot() {
  refreshBadges();
  if (location.hash.startsWith("#checkout/")) {
    return loadCheckout(location.hash.replace("#checkout/", ""));
  }
  try {
    return await loadDashboard();
  } catch {
    // Not signed in via HttpOnly cookie yet; show setup or login.
  }
  try {
    const s = await api("/api/auth/setup-status");
    show(s.initialized ? "view-login" : "view-setup");
  } catch {
    show("view-login");
  }
}

document.getElementById("setup-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  try {
    await api("/api/auth/setup", { method: "POST", body: JSON.stringify(fd) });
    await loadDashboard();
  } catch (err) {
    document.getElementById("setup-err").textContent = err.message;
  }
});

document.getElementById("login-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  try {
    await api("/api/auth/login", { method: "POST", body: JSON.stringify(fd) });
    await loadDashboard();
  } catch (err) {
    document.getElementById("login-err").textContent = err.message;
  }
});

document.getElementById("project-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  fd.operatorFeeBps = Number(fd.operatorFeeBps || 0);
  if (!fd.webhookUrl) delete fd.webhookUrl;
  try {
    const res = await api("/api/projects", { method: "POST", body: JSON.stringify(fd) });
    document.getElementById("proj-msg").textContent = `Created. API Key (save now): ${res.apiKey} · Webhook Secret: ${res.webhookSecret}`;
    e.target.reset();
    await loadDashboard();
  } catch (err) {
    document.getElementById("proj-msg").textContent = err.message;
  }
});

document.getElementById("payment-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  fd.chainId = Number(fd.chainId);
  const msg = document.getElementById("pay-msg");
  try {
    const res = await api("/api/payments", { method: "POST", body: JSON.stringify(fd) });
    clear(msg);
    msg.appendChild(document.createTextNode("Address: "));
    msg.appendChild(el("code", { class: "mono", text: res.payment.depositAddress }));
    msg.appendChild(document.createTextNode(" · "));
    msg.appendChild(el("a", { href: res.checkoutUrl, text: "Open Checkout" }));
    await loadDashboard();
  } catch (err) {
    msg.textContent = err.message;
  }
});

document.getElementById("sweep-trigger-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  const msg = document.getElementById("sweep-msg");
  try {
    const res = await api("/api/sweeps/trigger", {
      method: "POST",
      body: JSON.stringify({ chainId: Number(fd.chainId) }),
    });
    msg.textContent = res.queued ? `Queued batch ${res.batch.id}` : "No confirmed payments ready to sweep on this chain.";
    await loadDashboard();
  } catch (err) {
    msg.textContent = err.message;
  }
});

document.getElementById("totp-setup-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  const msg = document.getElementById("totp-msg");
  try {
    const res = await api("/api/auth/totp/setup", {
      method: "POST",
      body: JSON.stringify({ password: fd.password }),
    });
    document.getElementById("totp-secret-val").textContent = res.base32Secret;
    document.getElementById("totp-secret-box").classList.remove("hidden");
    document.getElementById("totp-verify-form").classList.remove("hidden");
    msg.textContent = "Scan or enter secret, then verify a 6-digit code.";
  } catch (err) {
    msg.textContent = err.message;
  }
});

document.getElementById("totp-verify-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  const msg = document.getElementById("totp-msg");
  try {
    await api("/api/auth/totp/verify", {
      method: "POST",
      body: JSON.stringify({ code: fd.code }),
    });
    document.getElementById("totp-verify-form").classList.add("hidden");
    document.getElementById("totp-secret-box").classList.add("hidden");
    msg.textContent = "2FA enabled. Fresh 6-digit codes are required on future logins.";
  } catch (err) {
    msg.textContent = err.message;
  }
});

document.getElementById("logout-btn").addEventListener("click", async () => {
  try { await api("/api/auth/logout", { method: "POST" }); } catch {}
  show("view-login");
});
window.addEventListener("hashchange", boot);
boot();
