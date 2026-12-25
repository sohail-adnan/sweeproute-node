const API = "";
const TOKEN_KEY = "sr_node_token";

function getToken() { return localStorage.getItem(TOKEN_KEY) || ""; }
function setToken(t) { t ? localStorage.setItem(TOKEN_KEY, t) : localStorage.removeItem(TOKEN_KEY); }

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
  ["view-setup", "view-login", "view-checkout", "view-dashboard"].forEach((v) => {
    document.getElementById(v).classList.toggle("hidden", v !== id);
  });
  document.getElementById("logout-btn").classList.toggle("hidden", id !== "view-dashboard");
}

async function api(path, opts = {}) {
  const headers = { "Content-Type": "application/json", ...(opts.headers || {}) };
  if (getToken()) headers["Authorization"] = `Bearer ${getToken()}`;
  const resp = await fetch(API + path, { ...opts, headers });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) throw new Error(data.error || `HTTP ${resp.status}`);
  return data;
}

async function refreshBadges() {
  try {
    const h = await api("/health");
    const hp = document.getElementById("health-pill");
    hp.textContent = `PG: ${h.postgres ? "ok" : "off"} · Valkey: ${h.valkey ? "ok" : "off"}`;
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
  if (s === "failed" || s === "failed_requeued" || s === "expired") return "badge badge-err";
  return "badge badge-pending";
}

async function loadCheckout(id) {
  show("view-checkout");
  const { payment } = await api(`/api/checkout/${encodeURIComponent(id)}`);
  const st = String(payment.status || "pending").toLowerCase();
  const coStatus = document.getElementById("co-status");
  coStatus.textContent = st.toUpperCase();
  coStatus.className = badgeClassForStatus(st);

  document.getElementById("step-1").classList.toggle("active", st === "pending");
  document.getElementById("step-2").classList.toggle("active", st === "detected" || st === "confirming");
  document.getElementById("step-3").classList.toggle("active", st === "confirmed" || st === "swept");

  document.getElementById("co-order").textContent = payment.orderId || "";
  document.getElementById("co-chain").textContent = `Chain ID ${payment.chainId}`;
  document.getElementById("co-amount").textContent = `${payment.expectedAmount} ${payment.tokenSymbol}`;
  document.getElementById("co-feemode").textContent = payment.feePayerMode || "";
  document.getElementById("co-address").textContent = payment.depositAddress || "";
  document.getElementById("co-copy").onclick = () => navigator.clipboard.writeText(payment.depositAddress || "");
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
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: p.orderId }),
        el("div", { class: "muted small mono wrap", text: `${p.depositAddress} · Chain ${p.chainId} (${p.expectedAmount} ${p.tokenSymbol})` }),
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
    if (b.status === "submitted") {
      actions.appendChild(el("button", {
        type: "button",
        class: "btn btn-primary btn-sm",
        text: "Mark Confirmed",
        onclick: async () => {
          try {
            await api(`/api/sweeps/${encodeURIComponent(b.id)}/confirmed`, {
              method: "POST",
              body: JSON.stringify({}),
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
    const label = c.rpcConfigured
      ? `Block ${c.lastProcessedBlock} · ${c.confirmationsRequired} confs` + (c.lastError ? ` · err: ${c.lastError}` : "")
      : "RPC not configured";
    list.appendChild(el("div", { class: "list-row" }, [
      el("div", {}, [
        el("strong", { text: `Chain ${c.chainId}` }),
        el("div", { class: "muted small wrap", text: label }),
      ]),
      el("span", { class: c.rpcConfigured && !c.lastError ? "badge badge-live" : "badge badge-pending", text: c.rpcConfigured ? "Active" : "Idle" }),
    ]));
  });
}

async function loadDashboard() {
  show("view-dashboard");
  const ov = await api("/api/overview");
  document.getElementById("st-mode").textContent = (ov.tenant?.mode || "—").toUpperCase();
  document.getElementById("st-projects").textContent = ov.projectCount;
  document.getElementById("st-payments").textContent = ov.recentPaymentCount;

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
}

async function boot() {
  refreshBadges();
  if (location.hash.startsWith("#checkout/")) {
    return loadCheckout(location.hash.replace("#checkout/", ""));
  }
  if (getToken()) {
    try { return await loadDashboard(); } catch { setToken(""); }
  }
  try {
    const s = await api("/api/auth/setup-status");
    show(s.initialized ? "view-login" : "view-setup");
  } catch {
    show("view-login");
  }
}

document.getElementById("pay-chain").addEventListener("change", (e) => {
  const id = Number(e.target.value);
  const hint = document.getElementById("pay-unit-hint");
  hint.textContent = (id === 56 || id === 97)
    ? "smallest units, 18 decimals = 1 USDT is 1000000000000000000"
    : "smallest units, 6 decimals = 1 USDC is 1000000";
});

document.getElementById("setup-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  try {
    const res = await api("/api/auth/setup", { method: "POST", body: JSON.stringify(fd) });
    setToken(res.token);
    await loadDashboard();
  } catch (err) {
    document.getElementById("setup-err").textContent = err.message;
  }
});

document.getElementById("login-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  try {
    const res = await api("/api/auth/login", { method: "POST", body: JSON.stringify(fd) });
    setToken(res.token);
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

document.getElementById("logout-btn").addEventListener("click", () => { setToken(""); boot(); });
window.addEventListener("hashchange", boot);
boot();
