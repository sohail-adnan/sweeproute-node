const API = "";
const TOKEN_KEY = "sr_node_token";

function getToken() { return localStorage.getItem(TOKEN_KEY) || ""; }
function setToken(t) { t ? localStorage.setItem(TOKEN_KEY, t) : localStorage.removeItem(TOKEN_KEY); }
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
  } catch {}
  try {
    const c = await api("/api/cloud/status");
    const cp = document.getElementById("cloud-pill");
    cp.textContent = `Cloud: ${c.healthy ? "connected" : c.mode}`;
    cp.className = "pill " + (c.healthy ? "pill-ok" : "pill-warn");
  } catch {}
}

async function loadCheckout(id) {
  show("view-checkout");
  const { payment } = await api(`/api/checkout/${id}`);
  document.getElementById("co-status").textContent = payment.status.toUpperCase();
  document.getElementById("co-order").textContent = payment.orderId;
  document.getElementById("co-chain").textContent = `Chain ID ${payment.chainId}`;
  document.getElementById("co-amount").textContent = `${payment.expectedAmount} ${payment.tokenSymbol}`;
  document.getElementById("co-feemode").textContent = payment.feePayerMode;
  document.getElementById("co-address").textContent = payment.depositAddress;
  document.getElementById("co-copy").onclick = () => navigator.clipboard.writeText(payment.depositAddress);
}

async function loadDashboard() {
  show("view-dashboard");
  const ov = await api("/api/overview");
  document.getElementById("st-mode").textContent = (ov.tenant?.mode || "—").toUpperCase();
  document.getElementById("st-projects").textContent = ov.projectCount;
  document.getElementById("st-payments").textContent = ov.recentPaymentCount;

  const { projects } = await api("/api/projects");
  const sel = document.getElementById("pay-project");
  sel.innerHTML = projects.map((p) => `<option value="${p.id}">${p.name}</option>`).join("");
  document.getElementById("projects-list").innerHTML = projects.length
    ? projects.map((p) => `<div class="list-row"><div><strong>${p.name}</strong><div class="muted small">${p.recipientAddress} · ${p.feePayerMode}</div></div><span class="badge badge-live">${p.operatorFeeBps} bps op</span></div>`).join("")
    : "No projects yet.";

  const { payments } = await api("/api/payments");
  document.getElementById("payments-list").innerHTML = payments.length
    ? payments.map((p) => `<div class="list-row"><div><strong>${p.orderId}</strong><div class="muted small">${p.depositAddress}</div></div><div><a href="/#checkout/${p.id}" class="btn btn-ghost small">Checkout</a> <span class="badge badge-pending">${p.status}</span></div></div>`).join("")
    : "No payments yet.";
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
  try {
    const res = await api("/api/projects", { method: "POST", body: JSON.stringify(fd) });
    document.getElementById("proj-msg").textContent = `Created. API Key (save now): ${res.apiKey}`;
    await loadDashboard();
  } catch (err) {
    document.getElementById("proj-msg").textContent = err.message;
  }
});

document.getElementById("payment-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  fd.chainId = Number(fd.chainId);
  fd.tokenDecimals = fd.chainId === 56 || fd.chainId === 97 ? 18 : 6;
  fd.tokenSymbol = fd.chainId === 56 || fd.chainId === 97 ? "USDT" : "USDC";
  try {
    const res = await api("/api/payments", { method: "POST", body: JSON.stringify(fd) });
    document.getElementById("pay-msg").innerHTML = `Address: <code>${res.payment.depositAddress}</code> · <a href="${res.checkoutUrl}">Open Checkout</a>`;
    await loadDashboard();
  } catch (err) {
    document.getElementById("pay-msg").textContent = err.message;
  }
});

document.getElementById("logout-btn").addEventListener("click", () => { setToken(""); boot(); });
window.addEventListener("hashchange", boot);
boot();
