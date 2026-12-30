"use strict";
/* SweepRoute operator dashboard. Every screen talks to the real node
   API. A screen with no API behind it says planned, never faked. */

const CHAIN_META = {
  8453: { name: "Base mainnet", testnet: false, decimals: 6, symbol: "USDC", rpc: "https://mainnet.base.org", explorer: "https://basescan.org/tx/", currency: { name: "ETH", symbol: "ETH", decimals: 18 } },
  84532: { name: "Base Sepolia testnet", testnet: true, decimals: 6, symbol: "USDC", rpc: "https://sepolia.base.org", explorer: "https://sepolia.basescan.org/tx/", currency: { name: "ETH", symbol: "ETH", decimals: 18 } },
  56: { name: "BNB Smart Chain mainnet", testnet: false, decimals: 18, symbol: "USDT", rpc: "https://bsc-dataseed.binance.org", explorer: "https://bscscan.com/tx/", currency: { name: "BNB", symbol: "BNB", decimals: 18 } },
  97: { name: "BNB Smart Chain testnet", testnet: true, decimals: 18, symbol: "USDT", rpc: "https://data-seed-prebsc-1-s1.binance.org:8545", explorer: "https://testnet.bscscan.com/tx/", currency: { name: "tBNB", symbol: "tBNB", decimals: 18 } },
};
// Explicit order, testnets first: numeric object keys sort 56 first, which
// would silently default invoice and sweep forms to BSC mainnet (18
// decimals) instead of a testnet. Never rely on key order for money forms.
const CHAIN_ORDER = [84532, 97, 8453, 56];
const ALLOWLISTED_CHAIN_TOKENS = {
  8453: "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913",
  84532: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
  56: "0x55d398326f99059ff775485246999027b3197955",
};
const ROLE_LABEL = {
  root: "Root owner", operator_admin: "Operator admin",
  merchant_admin: "Merchant admin", project_lead: "Project lead", viewer: "Viewer",
};

const state = { user: null, overview: null, projects: [], payments: [], page: "overview" };

function el(tag, attrs, children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = String(v);
    else if (k === "href") {
      const s = String(v);
      if (s.startsWith("/") || s.startsWith("#") || s.startsWith("https://") || s.startsWith("http://")) {
        node.setAttribute("href", s);
      }
    } else if (k.startsWith("on") && typeof v === "function") {
      node.addEventListener(k.slice(2), v);
    } else node.setAttribute(k, String(v));
  }
  for (const child of children || []) {
    if (child === null || child === undefined) continue;
    node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
  }
  return node;
}
function clear(node) { while (node.firstChild) node.removeChild(node.firstChild); }
function $(id) { return document.getElementById(id); }

async function api(path, opts, retried) {
  const options = opts || {};
  const headers = { "Content-Type": "application/json", ...(options.headers || {}) };
  const resp = await fetch(path, { credentials: "same-origin", ...options, headers });
  const data = await resp.json().catch(() => ({}));
  if (resp.status === 401 && !retried && !path.startsWith("/api/auth/")) {
    const refreshed = await fetch("/api/auth/refresh", {
      method: "POST", credentials: "same-origin",
      headers: { "Content-Type": "application/json" }, body: "{}",
    }).catch(() => null);
    if (refreshed && refreshed.ok) {
      const refreshedData = await refreshed.json().catch(() => ({}));
      if (refreshedData.user) state.user = refreshedData.user;
      return api(path, opts, true);
    }
  }
  if (!resp.ok) {
    const err = new Error(data.error || ("Request failed with code " + resp.status));
    err.status = resp.status;
    throw err;
  }
  return data;
}
function post(path, body) {
  return api(path, { method: "POST", body: JSON.stringify(body || {}) });
}

/* Theme: light and dark, remembered on this device in a plain cookie
   that holds only the word light or dark, never session data. */
function applyTheme(theme) {
  document.documentElement.setAttribute("data-theme", theme);
  document.cookie = "sr-theme=" + theme + "; Path=/; Max-Age=31536000; SameSite=Strict" +
    (location.protocol === "https:" ? "; Secure" : "");
  $("theme-btn").textContent = theme === "dark" ? "Light" : "Dark";
}
function initTheme() {
  let theme = null;
  for (const part of document.cookie.split(";")) {
    const [k, v] = part.trim().split("=");
    if (k === "sr-theme") theme = v;
  }
  if (theme !== "dark" && theme !== "light") {
    theme = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  applyTheme(theme);
  $("theme-btn").addEventListener("click", () => {
    applyTheme(document.documentElement.getAttribute("data-theme") === "dark" ? "light" : "dark");
  });
}

/* Plain-English health. Never a raw code, never a dash. */
async function refreshHealth() {
  const hp = $("health-pill");
  try {
    const h = await api("/health");
    const ok = h.postgres === true || h.status === "ok";
    hp.textContent = ok ? "Database healthy" : "Database problem";
    hp.className = "pill " + (ok ? "pill-ok" : "pill-warn");
  } catch (e) {
    hp.textContent = e.status === 401 ? "Database check needs sign in" : "Node not answering";
    hp.className = "pill pill-warn";
  }
  const cp = $("cloud-pill");
  if (!state.user && $("view-dashboard").classList.contains("hidden")) {
    cp.textContent = "Cloud check after sign in";
    cp.className = "pill";
    return;
  }
  try {
    const c = await api("/api/cloud/status");
    if (c.healthy) { cp.textContent = "Cloud connected"; cp.className = "pill pill-ok"; }
    else if (c.mode === "standalone") { cp.textContent = "No cloud set up, node works alone"; cp.className = "pill"; }
    else { cp.textContent = "Cloud not connected, node keeps working"; cp.className = "pill pill-warn"; }
  } catch (e) {
    cp.textContent = e.status === 404 ? "Cloud link is switched off" : "Cloud check needs sign in";
    cp.className = "pill";
  }
}

function formatTokenUnits(rawStr, decimals) {
  if (typeof rawStr !== "string" || !/^\d+$/.test(rawStr)) return "Unavailable";
  if (decimals === null || decimals === undefined || !/^\d+$/.test(String(decimals))) return "Unavailable";
  const dec = Number(decimals);
  if (!Number.isSafeInteger(dec) || dec < 0 || dec > 36) return "Unavailable";
  const s = BigInt(rawStr).toString().padStart(dec + 1, "0");
  if (dec === 0) return s;
  const intPart = s.slice(0, s.length - dec);
  let frac = s.slice(s.length - dec).replace(/0+$/, "");
  if (frac.length < 2) frac = frac.padEnd(2, "0");
  return intPart + "." + frac;
}
function dollarsToUnits(dollars, decimals) {
  const m = /^(\d+)(?:\.(\d+))?$/.exec(String(dollars).trim());
  if (!m) return null;
  const frac = (m[2] || "");
  if (frac.length > decimals) return null;
  return (BigInt(m[1]) * 10n ** BigInt(decimals) + BigInt(frac.padEnd(decimals, "0") || "0")).toString();
}
function chainName(chainId) {
  const meta = CHAIN_META[Number(chainId)];
  return meta ? meta.name : "Chain " + chainId;
}
function statusBadge(status) {
  const s = String(status || "").toLowerCase();
  const label = {
    pending: "Waiting", scanning: "Watching", confirming: "Confirming",
    complete: "Paid", confirmed: "Confirmed", swept: "Swept", queued: "Queued",
    submitted: "Submitted", failed: "Failed", expired: "Expired",
    cancelled: "Cancelled", delivered: "Delivered", live: "Live",
    planned: "Planned", submission_unknown: "Check needed",
  }[s] || (s ? s.replace(/_/g, " ") : "Unknown");
  /* Standard status pills: success / pending / failed / neutral. */
  const cls = ["complete", "confirmed", "swept", "delivered", "live"].includes(s)
    ? "badge badge-ok"
    : ["failed", "expired", "cancelled"].includes(s) ? "badge badge-err"
    : ["pending", "scanning", "confirming", "queued", "submitted"].includes(s) ? "badge badge-pending"
    : "badge badge-neutral";
  return el("span", { class: cls, text: label });
}

/* The split rail: one bar, merchant teal, operator copper, platform gold. */
function splitRail(payment) {
  const split = payment.split || {
    gross: payment.expectedAmount, merchant: payment.netAmount,
    operator: payment.operatorFee, platform: payment.platformFee,
  };
  const dec = payment.tokenDecimals;
  const sym = typeof payment.tokenSymbol === "string" && payment.tokenSymbol ? payment.tokenSymbol : "Unavailable";
  const gross = /^\d+$/.test(String(split.gross || "")) ? BigInt(split.gross) : 0n;
  const pct = (v) => {
    if (gross <= 0n || !/^\d+$/.test(String(v || ""))) return 0;
    return Math.max(0, Math.min(100, Number((BigInt(v) * 100n) / gross)));
  };
  const mPct = pct(split.merchant);
  const oPct = pct(split.operator);
  const pPct = Math.max(0, 100 - mPct - oPct);
  const fmt = (v) => formatTokenUnits(String(v || ""), dec);
  const bar = el("div", { class: "split-bar", role: "img",
    "aria-label": "Merchant " + fmt(split.merchant) + ", operator " + fmt(split.operator) +
      ", platform " + fmt(split.platform) + " " + sym }, [
    el("div", { class: "split-merchant w" + mPct, text: mPct >= 22 ? "Merchant " + fmt(split.merchant) : "" }),
    el("div", { class: "split-operator w" + Math.max(oPct, 1) }),
    el("div", { class: "split-platform w" + pPct, text: pPct >= 10 ? fmt(split.platform) : "" }),
  ]);
  return el("div", { class: "split-rail" }, [
    bar,
    el("div", { class: "split-legend" }, [
      el("span", { text: "Paid " + fmt(split.gross) + " " + sym }),
      el("span", { text: "Merchant " + fmt(split.merchant) }),
      el("span", { text: "Operator " + fmt(split.operator) }),
      el("span", { text: "Platform " + fmt(split.platform) + " (USD 1.00 + 1%)" }),
    ]),
  ]);
}

function panel(title, sub, children) {
  const p = el("section", { class: "panel" }, [el("h2", { text: title })]);
  if (sub) p.appendChild(el("p", { class: "muted small", text: sub }));
  for (const c of children || []) if (c) p.appendChild(c);
  return p;
}
function ledgerRow(title, sub, side) {
  return el("div", { class: "ledger-row" }, [
    el("div", { class: "ledger-main" }, [
      el("div", { class: "ledger-title", text: title }),
      sub ? el("div", { class: "ledger-sub", text: sub }) : null,
    ]),
    side ? el("div", { class: "ledger-side" }, Array.isArray(side) ? side : [side]) : null,
  ]);
}
function emptyNote(text) { return el("p", { class: "muted", text }); }
function errorNote(err) {
  const msg = err && err.status === 404
    ? "This part is switched off on this node, so there is nothing to show here."
    : "Could not load this: " + (err && err.message ? err.message : err);
  return el("p", { class: "err", role: "alert", text: msg });
}
function field(label, input) { return el("label", {}, [label, input]); }
function textInput(name, opts) {
  return el("input", { name, type: "text", ...(opts || {}) });
}
function projectSelect(id, includeDisabled) {
  const sel = el("select", { id, name: "projectId", required: "required" });
  const list = state.projects.filter((p) => includeDisabled || !p.disabledAt);
  if (!list.length) sel.appendChild(el("option", { value: "", text: "No active merchant yet. Add one first." }));
  list.forEach((p) => sel.appendChild(el("option", { value: p.id, text: p.name + (p.disabledAt ? " (removed)" : "") })));
  return sel;
}
function chainSelect(name, testnetOnly) {
  const sel = el("select", { name });
  CHAIN_ORDER.forEach((id) => {
    const meta = CHAIN_META[id];
    if (testnetOnly && !meta.testnet) return;
    sel.appendChild(el("option", { value: id, text: meta.name + " (" + meta.symbol + ")" }));
  });
  return sel;
}
async function reloadCore() {
  const [ov, proj, pay] = await Promise.all([
    api("/api/overview").catch(() => null),
    api("/api/projects").catch(() => ({ projects: [] })),
    api("/api/payments").catch(() => ({ payments: [] })),
  ]);
  state.overview = ov;
  if (ov && ov.user) state.user = ov.user;
  state.projects = proj.projects || [];
  state.payments = pay.payments || [];
}

/* ---------- Overview, health, alerts, backup, cloud ---------- */
/* Setup checklist: worked out only from records this page already
   loads (overview, projects, payments) plus the existing per-project
   sweep-settings read. A step is marked done only when those records
   prove it; anything else stays "To do", never guessed done. */
async function setupChecklist() {
  const projects = state.projects;
  const activeProjects = projects.filter((p) => !p.disabledAt);
  const hasProject = projects.length > 0;
  const webhookSet = activeProjects.some(
    (p) => typeof p.webhookUrl === "string" && p.webhookUrl.trim() !== "");
  let sweepSet = false;
  for (const p of activeProjects) {
    try {
      const { settings } = await api("/api/projects/" + encodeURIComponent(p.id) + "/sweep-settings");
      if (settings && settings.length) { sweepSet = true; break; }
    } catch (e) { /* this read cannot prove it; the step stays not done */ }
  }
  const items = [
    ["Create a merchant project", "A project is one merchant store, with its own wallet.", hasProject, "projects", "Projects"],
    ["Set a webhook on a project", "Paid messages go to the merchant system at this address.", webhookSet, "webhooks", "Webhooks"],
    ["Create an API key", "A key is issued when a project is created. Rotate it from the API keys page.", hasProject, "api-keys", "API keys"],
    ["Save sweep settings", "Say when paid deposits are sent on, and the smallest amount that moves.", sweepSet, "sweep-settings", "Sweep settings"],
    ["Create your first invoice", "Each invoice gets its own deposit address and checkout page.", state.payments.length > 0, "create-invoice", "Create invoice"],
    ["Receive your first payment", "A payment counts here only when it is fully paid.", state.payments.some((p) => p.status === "complete"), "transactions", "Transactions"],
  ];
  const doneCount = items.filter((i) => i[2]).length;
  const rows = items.map(([label, hint, done, page, pageLabel]) => el("div", { class: "check-row" }, [
    el("div", { class: "check-main" }, [
      el("div", { class: "ledger-title", text: label }),
      el("div", { class: "ledger-sub", text: hint }),
    ]),
    el("div", { class: "check-side" }, [
      el("span", { class: "badge " + (done ? "badge-ok" : "badge-neutral"), text: done ? "Done" : "To do" }),
      done ? null : el("button", { class: "btn btn-ghost btn-sm", type: "button", text: pageLabel, onclick: () => go(page) }),
    ]),
  ]));
  return panel("Get set up", doneCount === items.length
    ? "Every step is done. This list is worked out from this node's own records."
    : doneCount + " of " + items.length + " steps done. This list is worked out from this node's own records; a step is marked done only when the records prove it.", rows);
}

async function pageOverview(main) {
  await reloadCore();
  main.appendChild(await setupChecklist());
  const ov = state.overview || {};
  const active = state.projects.filter((p) => !p.disabledAt).length;
  const paid = state.payments.filter((p) => p.status === "complete");
  const sum = (key) => paid.reduce((a, p) => a + (/^\d+$/.test(String(p[key] || "")) ? BigInt(p[key]) : 0n), 0n);
  const dec = paid.length ? paid[0].tokenDecimals : null;
  const sym = paid.length && typeof paid[0].tokenSymbol === "string" && paid[0].tokenSymbol
    ? paid[0].tokenSymbol : "Unavailable";
  const commissionText = (key) => {
    const formatted = formatTokenUnits(sum(key).toString(), dec);
    return formatted === "Unavailable" || sym === "Unavailable" ? "Unavailable" : formatted + " " + sym;
  };
  const stats = el("div", { class: "stats" }, [
    ["Active merchants", String(active)],
    ["Projects", String(state.projects.length)],
    ["Recent payments", String(state.payments.length)],
    ["Paid payments", String(paid.length)],
    ["Operator commission", commissionText("operatorFee")],
    ["Platform commission", commissionText("platformFee")],
  ].map(([label, value]) => el("div", { class: "stat" }, [
    el("div", { class: "stat-num num", text: value }),
    el("div", { class: "stat-label", text: label }),
  ])));
  main.appendChild(stats);
  const latest = state.payments[0];
  main.appendChild(panel("Latest payment split",
    "Every payment splits three ways. The merchant share, your operator share and the platform share add up to the amount paid.",
    latest ? [splitRail(latest),
      el("p", { class: "muted small", text: "Order " + latest.orderId + " on " + chainName(latest.chainId) + "." }),
      el("div", { class: "btn-row" }, [
        el("button", { class: "btn btn-primary", type: "button", text: "Create invoice", onclick: () => go("create-invoice") }),
        el("button", { class: "btn btn-ghost", type: "button", text: "See all transactions", onclick: () => go("transactions") }),
      ])]
      : [emptyNote("No payments yet. Create your first invoice to see the split here."),
         el("button", { class: "btn btn-primary", type: "button", text: "Create invoice", onclick: () => go("create-invoice") })]));
  const tenant = ov.tenant || {};
  main.appendChild(panel("This node", null, [el("div", { class: "ledger" }, [
    ledgerRow("Business", tenant.name || "Name unavailable", null),
    ledgerRow("Mode", { hybrid: "Operator and merchant together", operator: "Operator with sub-merchants", merchant: "Merchant only" }[tenant.mode] || "Mode unavailable", null),
    ledgerRow("Platform fee", "USD 1.00 plus 1% on each payment", null),
    ledgerRow("Operator fee wallet", tenant.operatorCollector || "Not set yet", null),
    ledgerRow("Money safety", "This node never holds customer money or private keys. Merchants talk only to this node. The cloud holds no money and no merchant data.", null),
  ])]));
}

async function pageHealth(main) {
  const box = panel("Health", "Plain words, checked live from this node.", [emptyNote("Checking now.")]);
  main.appendChild(box);
  try {
    const h = await api("/health");
    const rows = el("div", { class: "ledger" }, [
      ledgerRow("Database", h.postgres ? "Database healthy. Records can be read and saved." : "Database problem. Check the database, then reload this page.", statusBadge(h.postgres ? "live" : "failed")),
      ledgerRow("Custody", "No customer money or private keys are held on this node.", null),
      ledgerRow("Networks set up", (h.chains && h.chains.length) ? h.chains.map(chainName).join(", ") : "No network is set up yet.", null),
    ]);
    box.replaceChildren(el("h2", { text: "Health" }), rows);
  } catch (err) { box.appendChild(errorNote(err)); }
  refreshHealth();
}

async function pageAlerts(main) {
  const box = panel("Alerts", "Problems that need your attention.", [emptyNote("Checking now.")]);
  main.appendChild(box);
  try {
    const { alerts } = await api("/api/alerts");
    clear(box); box.appendChild(el("h2", { text: "Alerts" }));
    if (!alerts || !alerts.length) { box.appendChild(emptyNote("No alerts. Everything looks calm.")); return; }
    const rows = el("div", { class: "ledger" });
    alerts.forEach((a) => rows.appendChild(ledgerRow(
      String(a.kind || "alert").replace(/_/g, " "), a.message || "",
      statusBadge(a.severity === "high" ? "failed" : "pending"))));
    box.appendChild(rows);
  } catch (err) { box.appendChild(errorNote(err)); }
}

async function pageBackup(main) {
  const box = panel("Backup", "A fresh, checked backup means this node can be restored.", [emptyNote("Checking now.")]);
  main.appendChild(box);
  try {
    const b = await api("/api/backup/status");
    const age = b.newestAgeSecs === null || b.newestAgeSecs === undefined
      ? "No backup file found yet."
      : "Newest backup is " + Math.round(b.newestAgeSecs / 3600) + " hour(s) old.";
    clear(box); box.appendChild(el("h2", { text: "Backup" }));
    box.appendChild(el("div", { class: "ledger" }, [
      ledgerRow("Freshness", age, statusBadge(b.fresh ? "live" : "failed")),
      ledgerRow("Checked", b.verified ? "The backup file passed its integrity check." : "The backup file has not passed its integrity check.", statusBadge(b.verified ? "live" : "pending")),
      ledgerRow("Detail", b.detail || "No detail reported.", null),
      ledgerRow("Folder", b.directory || "Folder unavailable", null),
    ]));
  } catch (err) { box.appendChild(errorNote(err)); }
}

async function pageCloud(main) {
  const box = panel("Cloud link", "The cloud is operator control only. It holds no money, no merchant data and no secret values. If the cloud is down, this node keeps working on its last signed settings, and old paid deposits still sweep.", [emptyNote("Checking now.")]);
  main.appendChild(box);
  try {
    const c = await api("/api/cloud/status");
    clear(box);
    box.appendChild(el("h2", { text: "Cloud link" }));
    box.appendChild(el("div", { class: "ledger" }, [
      ledgerRow("Connection", c.healthy ? "Cloud connected." : (c.mode === "standalone" ? "No cloud is set up. This node works alone." : "Cloud not connected. This node keeps working."),
        statusBadge(c.healthy ? "live" : "pending")),
      ledgerRow("Mode", c.mode || "Mode unavailable", null),
      ledgerRow("Active address", c.activeEndpoint || "None right now", null),
    ]));
  } catch (err) { box.appendChild(errorNote(err)); }
  /* Platform collector safety: audit list plus veto. */
  const auditBox = panel("Platform fee wallet changes",
    "If a change to the platform fee wallet is announced, it is recorded here. You can veto a change you did not expect.",
    [emptyNote("Loading the record.")]);
  main.appendChild(auditBox);
  try {
    const { entries } = await api("/api/platform-collector/audit");
    clear(auditBox);
    auditBox.appendChild(el("h2", { text: "Platform fee wallet changes" }));
    if (!entries || !entries.length) auditBox.appendChild(emptyNote("No fee wallet changes have been announced."));
    else {
      const rows = el("div", { class: "ledger" });
      entries.slice(-20).reverse().forEach((e) => rows.appendChild(
        ledgerRow(String(e.event || e.kind || "change").replace(/_/g, " "),
          JSON.stringify(e), null)));
      auditBox.appendChild(rows);
    }
  } catch (err) {
    clear(auditBox);
    auditBox.appendChild(el("h2", { text: "Platform fee wallet changes" }));
    auditBox.appendChild(emptyNote("No cloud link is set up on this node, so there are no announced fee wallet changes to show."));
  }
  const msg = el("p", { class: "muted small", role: "status" });
  const form = el("form", {}, [
    field("Network number", textInput("chainId", { inputmode: "numeric", required: "required", placeholder: "84532" })),
    field("Change number (epoch)", textInput("epoch", { inputmode: "numeric", required: "required" })),
    el("button", { class: "btn btn-danger", type: "submit", text: "Veto this change" }),
    msg,
  ]);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(form).entries());
    try {
      await post("/api/platform-collector/veto", { chainId: Number(fd.chainId), epoch: Number(fd.epoch) });
      msg.textContent = "Change vetoed. The old fee wallet stays in place.";
    } catch (err) { msg.textContent = err.message; }
  });
  main.appendChild(panel("Veto a fee wallet change", "Only the root owner or operator admin can veto.", [form]));
}

/* ---------- Merchants and projects ---------- */
function merchantRow(p) {
  const msg = el("p", { class: "muted small", role: "status" });
  const actions = el("div", { class: "btn-row" });
  if (p.disabledAt) {
    actions.appendChild(el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Make active again",
      onclick: async () => {
        try { const r = await post("/api/projects/" + encodeURIComponent(p.id) + "/enable"); msg.textContent = r.message; await reloadCore(); go("merchants"); }
        catch (err) { msg.textContent = err.message; }
      } }));
  } else {
    actions.appendChild(el("button", { class: "btn btn-danger btn-sm", type: "button", text: "Remove merchant",
      onclick: async () => {
        if (!window.confirm("Remove " + p.name + "? New invoices stop. Nothing is deleted. Old paid deposits still sweep to the merchant wallet.")) return;
        try { const r = await post("/api/projects/" + encodeURIComponent(p.id) + "/disable"); msg.textContent = r.message; await reloadCore(); go("merchants"); }
        catch (err) { msg.textContent = err.message; }
      } }));
  }
  const paidHere = state.payments.filter((pay) => pay.projectId === p.id && pay.status === "complete");
  const commission = paidHere.reduce((a, pay) => a + (/^\d+$/.test(String(pay.operatorFee || "")) ? BigInt(pay.operatorFee) : 0n), 0n);
  const dec = paidHere.length ? paidHere[0].tokenDecimals : null;
  return el("div", { class: "ledger-row" }, [
    el("div", { class: "ledger-main" }, [
      el("div", { class: "ledger-title", text: p.name }),
      el("div", { class: "ledger-sub", text: "Wallet " + p.recipientAddress }),
      el("div", { class: "ledger-sub", text:
        (p.feePayerMode === "customer_pays" ? "Customer pays the fee. " : "Merchant absorbs the fee. ") +
        "Your markup is " + (Number(p.operatorFeeBps || 0) / 100) + "%. " +
        "Operator commission so far: " + formatTokenUnits(commission.toString(), dec) + "." }),
      actions, msg,
    ]),
    el("div", { class: "ledger-side" }, [statusBadge(p.disabledAt ? "cancelled" : "live")]),
  ]);
}

async function pageMerchants(main) {
  await reloadCore();
  const rows = el("div", { class: "ledger" });
  if (!state.projects.length) rows.appendChild(emptyNote("No merchants yet. Add your first merchant to start taking payments."));
  state.projects.forEach((p) => rows.appendChild(merchantRow(p)));
  main.appendChild(panel("All merchants",
    "Each merchant is a project with its own wallet, API key and webhook. Removing a merchant stops new invoices and never deletes records, so old paid deposits still sweep.",
    [rows, el("div", { class: "btn-row" }, [
      el("button", { class: "btn btn-primary", type: "button", text: "Add merchant", onclick: () => go("add-merchant") }),
    ])]));
}

function merchantForm(title, sub, after) {
  const msg = el("div", { role: "status" });
  const form = el("form", {}, [
    field("Merchant or project name", textInput("name", { required: "required", placeholder: "Online store" })),
    field("Merchant wallet address", textInput("recipientAddress", { required: "required", placeholder: "0x wallet address" })),
    field("Webhook address, optional", textInput("webhookUrl", { type: "url", placeholder: "https://example.com/webhooks/sweeproute" })),
    field("Who pays the fee", (() => {
      const s = el("select", { name: "feePayerMode" }, [
        el("option", { value: "merchant_absorbs", text: "Merchant absorbs the fee" }),
        el("option", { value: "customer_pays", text: "Customer pays the fee on top" }),
      ]);
      return s;
    })()),
    field("Your operator markup in percent, 0 to 15", textInput("operatorMarkupPct", { type: "number", min: "0", max: "15", step: "0.01", value: "0" })),
    el("button", { class: "btn btn-primary", type: "submit", text: title }),
    msg,
  ]);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(form).entries());
    const body = {
      name: fd.name, recipientAddress: fd.recipientAddress,
      feePayerMode: fd.feePayerMode,
      operatorFeeBps: Math.round(Number(fd.operatorMarkupPct || 0) * 100),
    };
    if (fd.webhookUrl) body.webhookUrl = fd.webhookUrl;
    try {
      const res = await post("/api/projects", body);
      clear(msg);
      msg.appendChild(el("div", { class: "secret-once" }, [
        el("strong", { text: "Save these now. They are shown once only." }),
        el("p", { class: "wrap", text: "API key: " + res.apiKey }),
        el("p", { class: "wrap", text: "Webhook secret: " + res.webhookSecret }),
      ]));
      form.reset();
      await reloadCore();
      if (after) after();
    } catch (err) { clear(msg); msg.appendChild(el("p", { class: "err", text: err.message })); }
  });
  return panel(title, sub, [form]);
}

async function pageAddMerchant(main) {
  main.appendChild(merchantForm("Add merchant",
    "The merchant keeps their own wallet. You never hold their money. After saving, give the merchant their API key once, in a safe way."));
}
async function pageProjects(main) {
  await reloadCore();
  const rows = el("div", { class: "ledger" });
  if (!state.projects.length) rows.appendChild(emptyNote("No projects yet. Create your first project."));
  state.projects.forEach((p) => rows.appendChild(ledgerRow(p.name,
    "Wallet " + p.recipientAddress + ". Webhook: " + (p.webhookUrl || "not set") + ".",
    statusBadge(p.disabledAt ? "cancelled" : "live"))));
  main.appendChild(panel("All projects", "A project is one merchant store with its own wallet, key and webhook.", [
    rows,
    el("div", { class: "btn-row" }, [
      el("button", { class: "btn btn-primary", type: "button", text: "Create project", onclick: () => go("create-project") }),
      el("button", { class: "btn btn-ghost", type: "button", text: "Sweep settings", onclick: () => go("sweep-settings") }),
    ]),
  ]));
}
async function pageCreateProject(main) {
  main.appendChild(merchantForm("Create project",
    "Fee status is shown on the merchant list before you rely on it. The API key and webhook secret are shown once."));
}

async function pageSweepSettings(main) {
  await reloadCore();
  const listBox = el("div", {}, [emptyNote("Pick a project to see its sweep settings.")]);
  const sel = projectSelect("ss-project", true);
  const load = async () => {
    if (!sel.value) return;
    clear(listBox); listBox.appendChild(emptyNote("Loading settings."));
    try {
      const { settings } = await api("/api/projects/" + encodeURIComponent(sel.value) + "/sweep-settings");
      clear(listBox);
      if (!settings || !settings.length) { listBox.appendChild(emptyNote("No sweep settings saved for this project yet. Save one below.")); return; }
      const rows = el("div", { class: "ledger" });
      settings.forEach((s) => rows.appendChild(ledgerRow(chainName(s.chainId),
        "Smallest sweep " + formatTokenUnits(s.minSweepAmount, s.tokenDecimals) + " " + s.tokenSymbol +
        ". Longest wait " + Math.round(s.maxSweepWaitSecs / 3600) + " hour(s). Fee status " + s.feeStatus + ".",
        statusBadge(s.feeStatus))));
      listBox.appendChild(rows);
    } catch (err) { clear(listBox); listBox.appendChild(errorNote(err)); }
  };
  sel.addEventListener("change", load);
  main.appendChild(panel("Sweep settings", "When paid deposits are sent on to the merchant, operator and platform wallets.", [
    field("Project", sel), listBox,
  ]));
  const msg = el("p", { class: "muted small", role: "status" });
  const chainSel = chainSelect("chainId", false);
  const form = el("form", {}, [
    field("Network", chainSel),
    field("Smallest sweep amount in US dollars", textInput("minDollars", { inputmode: "decimal", value: "0" })),
    field("Longest wait in hours", textInput("waitHours", { type: "number", min: "1", value: "6" })),
    field("Fee status", (() => el("select", { name: "feeStatus" }, [
      el("option", { value: "planned", text: "Planned" }),
      el("option", { value: "pending", text: "Pending" }),
      el("option", { value: "live", text: "Live" }),
    ]))()),
    el("button", { class: "btn btn-primary", type: "submit", text: "Save sweep settings" }),
    msg,
  ]);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!sel.value) { msg.textContent = "Add a merchant first, then save sweep settings."; return; }
    const fd = Object.fromEntries(new FormData(form).entries());
    const meta = CHAIN_META[Number(fd.chainId)];
    const minUnits = dollarsToUnits(fd.minDollars || "0", meta.decimals);
    if (minUnits === null) { msg.textContent = "Check the smallest sweep amount. Use a number like 5 or 5.50."; return; }
    try {
      await api("/api/projects/" + encodeURIComponent(sel.value) + "/sweep-settings", {
        method: "PUT",
        body: JSON.stringify({
          chainId: Number(fd.chainId), minSweepAmount: minUnits,
          addressActivationBalance: "0",
          maxSweepWaitSecs: Math.max(60, Math.round(Number(fd.waitHours || 6) * 3600)),
          feeStatus: fd.feeStatus, contractRateBps: 100,
        }),
      });
      msg.textContent = "Sweep settings saved.";
      await load();
    } catch (err) { msg.textContent = err.message; }
  });
  main.appendChild(panel("Save sweep settings", null, [form]));
  if (sel.value) load();
}

/* ---------- Money: invoices, transactions, sweeps, escrow, watcher ---------- */
function paymentRow(p, withSplit) {
  const project = state.projects.find((x) => x.id === p.projectId);
  const children = [
    el("div", { class: "ledger-title", text: "Order " + p.orderId }),
    el("div", { class: "ledger-sub", text:
      (project ? project.name + " · " : "") + chainName(p.chainId) + " · " +
      formatTokenUnits(p.expectedAmount, p.tokenDecimals) + " " + p.tokenSymbol +
      " · received " + formatTokenUnits(p.receivedAmount, p.tokenDecimals) }),
    el("div", { class: "ledger-sub wrap", text: "Deposit address " + (p.depositAddress || "unavailable") }),
  ];
  if (withSplit) children.push(splitRail(p));
  children.push(el("div", { class: "btn-row" }, [
    el("a", { class: "btn btn-ghost btn-sm", href: "/#checkout/" + encodeURIComponent(p.id), text: "Open checkout and QR" }),
  ]));
  return el("div", { class: "ledger-row" }, [
    el("div", { class: "ledger-main" }, children),
    el("div", { class: "ledger-side" }, [statusBadge(p.status)]),
  ]);
}

async function pageInvoices(main) {
  await reloadCore();
  const rows = el("div", { class: "ledger" });
  if (!state.payments.length) rows.appendChild(emptyNote("No invoices yet. Create your first invoice."));
  state.payments.forEach((p) => rows.appendChild(paymentRow(p, false)));
  main.appendChild(panel("Invoices", "Each invoice has its own deposit address and checkout page with a QR code.", [
    rows,
    el("div", { class: "btn-row" }, [
      el("button", { class: "btn btn-primary", type: "button", text: "Create invoice", onclick: () => go("create-invoice") }),
    ]),
  ]));
}

async function pageCreateInvoice(main) {
  await reloadCore();
  // Clone the static form from index.html so the invoice form the operator
  // sees is the same form the checkout contract checks: baseAmount is a
  // required numeric field, and its visible value is what gets submitted.
  const template = $("create-invoice-template");
  const form = template.content.firstElementChild.cloneNode(true);
  const msg = form.querySelector("#create-invoice-msg");
  const projectSel = form.querySelector('[name="projectId"]');
  const chainSel = form.querySelector('[name="chainId"]');
  const dollarsInput = form.querySelector('[name="amountDollars"]');
  const baseAmountInput = form.querySelector('[name="baseAmount"]');
  const activeProjects = state.projects.filter((p) => !p.disabledAt);
  if (!activeProjects.length) {
    projectSel.appendChild(el("option", { value: "", text: "No active merchant yet. Add one first." }));
  }
  activeProjects.forEach((p) => projectSel.appendChild(el("option", { value: p.id, text: p.name })));
  CHAIN_ORDER.forEach((id) => {
    const meta = CHAIN_META[id];
    chainSel.appendChild(el("option", { value: id, text: meta.name + " (" + meta.symbol + ")" }));
  });
  const syncFromDollars = () => {
    const meta = CHAIN_META[Number(chainSel.value)];
    const units = meta ? dollarsToUnits(dollarsInput.value, meta.decimals) : null;
    baseAmountInput.value = units === null ? "" : units;
  };
  const syncFromBaseAmount = () => {
    const meta = CHAIN_META[Number(chainSel.value)];
    if (!meta || !/^\d+$/.test(baseAmountInput.value)) { dollarsInput.value = ""; return; }
    const dollars = formatTokenUnits(baseAmountInput.value, meta.decimals);
    dollarsInput.value = dollars === "Unavailable" ? "" : dollars;
  };
  dollarsInput.addEventListener("input", syncFromDollars);
  baseAmountInput.addEventListener("input", syncFromBaseAmount);
  chainSel.addEventListener("change", syncFromDollars);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(form).entries());
    if (!fd.projectId) { clear(msg); msg.appendChild(el("p", { class: "err", text: "Add a merchant first, then create an invoice." })); return; }
    const meta = CHAIN_META[Number(fd.chainId)];
    if (!meta) { clear(msg); msg.appendChild(el("p", { class: "err", text: "Choose a network first." })); return; }
    // Submit the visible baseAmount exactly, and refuse if the dollar box
    // no longer matches it. Never silently send a different amount.
    const units = dollarsToUnits(fd.amountDollars, meta.decimals);
    if (!/^\d+$/.test(String(fd.baseAmount || "")) || BigInt(fd.baseAmount) <= 0n ||
        units === null || BigInt(units) !== BigInt(fd.baseAmount)) {
      clear(msg); msg.appendChild(el("p", { class: "err", text: "Check the amount. Use a number like 10 or 10.50, and check the exact smallest-units amount matches." })); return;
    }
    try {
      const res = await post("/api/payments", {
        projectId: fd.projectId, chainId: Number(fd.chainId),
        orderId: fd.orderId, baseAmount: fd.baseAmount,
      });
      clear(msg);
      msg.appendChild(el("p", { text: "Invoice created. Deposit address: " + res.payment.depositAddress }));
      msg.appendChild(splitRail(res.payment));
      msg.appendChild(el("div", { class: "btn-row" }, [
        el("a", { class: "btn btn-primary", href: res.checkoutUrl, text: "Open checkout and QR" }),
      ]));
      await reloadCore();
    } catch (err) { clear(msg); msg.appendChild(el("p", { class: "err", text: err.message })); }
  });
  main.appendChild(panel("Create invoice", "The customer pays the exact amount to a fresh deposit address. You, the merchant and the platform are paid by the sweep.", [form]));
}

async function pageTransactions(main) {
  await reloadCore();
  const rows = el("div", { class: "ledger" });
  if (!state.payments.length) rows.appendChild(emptyNote("No transactions yet. Paid invoices will show their split here."));
  state.payments.forEach((p) => rows.appendChild(paymentRow(p, true)));
  const paid = state.payments.filter((p) => p.status === "complete");
  let totals = null;
  if (paid.length) {
    const dec = paid[0].tokenDecimals;
    const sym = typeof paid[0].tokenSymbol === "string" && paid[0].tokenSymbol ? paid[0].tokenSymbol : "Unavailable";
    const sum = (k) => paid.reduce((a, p) => a + (/^\d+$/.test(String(p[k] || "")) ? BigInt(p[k]) : 0n), 0n);
    totals = el("p", { class: "muted", text:
      "Paid totals: merchant " + formatTokenUnits(sum("netAmount").toString(), dec) +
      ", operator " + formatTokenUnits(sum("operatorFee").toString(), dec) +
      ", platform " + formatTokenUnits(sum("platformFee").toString(), dec) + " " + sym + "." });
  }
  main.appendChild(panel("Transactions and commission",
    "Merchant, operator and platform shares come from the saved payment record. They always add up to the amount paid.",
    [totals, rows]));
}

async function pageSweeps(main) {
  const msg = el("p", { class: "muted small", id: "sweep-msg", role: "status" });
  const chainSel = chainSelect("chainId", false);
  const trigger = el("form", { class: "btn-row", id: "sweep-trigger-form" }, [
    chainSel,
    el("button", { class: "btn btn-primary", type: "submit", text: "Queue sweep batch" }),
  ]);
  trigger.addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const res = await post("/api/sweeps/trigger", { chainId: Number(chainSel.value) });
      const text = res.queued
        ? "Sweep batch queued. Sign and send it from your wallet, then mark it submitted."
        : "No confirmed payments are ready to sweep on this network yet.";
      // Re-render first, then write to the fresh status line: writing to
      // the old one would be wiped by go() and the operator sees nothing.
      await go("sweeps");
      const fresh = $("sweep-msg");
      if (fresh) fresh.textContent = text;
    } catch (err) { msg.textContent = err.message; }
  });
  main.appendChild(panel("Sweeps",
    "A sweep sends paid deposits on to the merchant, operator and platform wallets. This node prepares the batch; your wallet signs it. Old paid deposits always sweep, even if a merchant was removed.",
    [trigger, msg]));
  const box = panel("Sweep batches", null, [emptyNote("Loading batches.")]);
  main.appendChild(box);
  try {
    const { batches } = await api("/api/sweeps");
    clear(box); box.appendChild(el("h2", { text: "Sweep batches" }));
    if (!batches || !batches.length) { box.appendChild(emptyNote("No sweep batches yet. Queue one above when payments are confirmed.")); return; }
    const rows = el("div", { class: "ledger" });
    batches.forEach((b) => {
      const actions = el("div", { class: "btn-row" });
      if (b.calldata) actions.appendChild(el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Copy sweep data",
        onclick: async () => { await navigator.clipboard.writeText(b.calldata); msg.textContent = "Sweep data copied for batch " + String(b.id).slice(0, 8) + "."; } }));
      if (b.status === "queued" || b.status === "pending_submission") {
        actions.appendChild(el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Mark submitted",
          onclick: async () => {
            const txHash = window.prompt("Paste the transaction hash you sent from your wallet:");
            if (!txHash) return;
            try { await post("/api/sweeps/" + encodeURIComponent(b.id) + "/submitted", { txHash: txHash.trim() }); go("sweeps"); }
            catch (err) { msg.textContent = err.message; }
          } }));
      }
      if (b.status === "submitted" && b.txHash) {
        actions.appendChild(el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Mark confirmed",
          onclick: async () => {
            try { await post("/api/sweeps/" + encodeURIComponent(b.id) + "/confirmed", { txHash: b.txHash }); go("sweeps"); }
            catch (err) { msg.textContent = err.message; }
          } }));
      }
      if (["queued", "pending_submission", "submitted", "failed"].includes(b.status)) {
        actions.appendChild(el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Requeue if it failed",
          onclick: async () => {
            const reason = window.prompt("Why did it fail? This note is saved with the batch.", "reverted or dropped") || "";
            try { await post("/api/sweeps/" + encodeURIComponent(b.id) + "/requeue", { reason }); go("sweeps"); }
            catch (err) { msg.textContent = err.message; }
          } }));
      }
      rows.appendChild(el("div", { class: "ledger-row" }, [
        el("div", { class: "ledger-main" }, [
          el("div", { class: "ledger-title", text: "Batch " + String(b.id).slice(0, 8) + " on " + chainName(b.chainId) }),
          el("div", { class: "ledger-sub wrap", text: b.itemCount + " deposit(s), total " + b.totalGross + " smallest units." + (b.txHash ? " Transaction " + b.txHash : "") }),
          actions,
        ]),
        el("div", { class: "ledger-side" }, [statusBadge(b.status)]),
      ]));
    });
    box.appendChild(rows);
  } catch (err) { box.appendChild(errorNote(err)); }
}

async function pageEscrow(main) {
  main.appendChild(el("div", { class: "notice" }, [
    el("strong", { text: "Escrow is tied to the OLD beneficiary wallet. " }),
    document.createTextNode("Only that old wallet can sign the claim. Changing the dashboard wallet alone does NOT move escrow. A new wallet receives the funds only if the old wallet claims to it. This node never holds keys; your browser wallet signs and pays the network fee."),
  ]));
  const msg = el("p", { class: "muted small", id: "escrow-msg", role: "status" });
  const list = el("div", { class: "ledger", id: "escrow-list" }, [emptyNote("Loading escrow.")]);
  main.appendChild(panel("Escrowed Funds", "Money held back because a payout wallet was blocked. It stays claimable by the old wallet.", [msg, list]));
  if (window.SweepRouteEscrow) {
    window.SweepRouteEscrow.refresh({
      api, el, clear, formatTokenUnits,
      chainMeta: CHAIN_META, ethereum: window.ethereum,
    }).catch(() => {});
  }
}

async function pageWatcher(main) {
  const box = panel("Chain watcher", "The watcher sees payments, waits for confirmations, then marks invoices paid.", [emptyNote("Checking now.")]);
  main.appendChild(box);
  try {
    const { chains } = await api("/api/watcher/status");
    clear(box); box.appendChild(el("h2", { text: "Chain watcher" }));
    if (!chains || !chains.length) { box.appendChild(emptyNote("No networks are set up yet.")); return; }
    const rows = el("div", { class: "ledger" });
    chains.forEach((c) => {
      const healthy = c.rpcConfigured && !c.lastError && c.integrityVerified;
      rows.appendChild(ledgerRow(chainName(c.chainId),
        !c.rpcConfigured ? "No network connection is set up for this chain yet."
          : "Last block seen " + c.lastProcessedBlock + ". Needs " + c.confirmationsRequired + " confirmation(s)." +
            (c.lastError ? " Last problem: " + c.lastError : "") +
            (c.integrityVerified ? " Chain identity checked." : " Chain identity not proven yet" + (c.integrityError ? ": " + c.integrityError : ".")),
        statusBadge(healthy ? "live" : "pending")));
    });
    box.appendChild(rows);
  } catch (err) { box.appendChild(errorNote(err)); }
}

/* ---------- Money: off-ramp (wallet balance + conversions) ---------- */
const OFFRAMP_STAGES = [
  ["awaiting_transfer", "Waiting for your signed transfer"],
  ["transfer_submitted", "Transfer sent — waiting for the chain and your exchange to confirm"],
  ["credited", "Credited at your exchange"],
  ["sell_placed", "Sell order placed"],
  ["sold", "Sold"],
  ["withdrawal_requested", "Fiat payout requested to your bank"],
  ["completed", "Completed"],
];
function offrampStageLabel(stage) {
  const found = OFFRAMP_STAGES.find(([key]) => key === stage);
  return found ? found[1] : stage;
}
function offrampMoneyLocation(job) {
  const stage = job.failedStage || job.stage;
  if (stage === "awaiting_transfer") return "in your contract wallet";
  if (stage === "transfer_submitted" || stage === "credited") return "in your exchange account";
  if (stage === "sell_placed" || stage === "sold") return "in your exchange account";
  if (stage === "withdrawal_requested") return "being paid out by your exchange to your bank account";
  return "in your bank account";
}
function fiatMinor(minor) {
  if (minor === null || minor === undefined) return "Unavailable";
  return formatTokenUnits(String(minor), 2);
}
function toMinorUnits(text, decimals) {
  const clean = String(text || "").trim();
  if (!/^\d+(\.\d+)?$/.test(clean)) return null;
  const [whole, fracRaw = ""] = clean.split(".");
  if (fracRaw.length > decimals) return null;
  const frac = (fracRaw + "0".repeat(decimals)).slice(0, decimals);
  const value = BigInt(whole) * (10n ** BigInt(decimals)) + BigInt(frac || "0");
  if (value <= 0n || value > BigInt(Number.MAX_SAFE_INTEGER)) return null;
  return Number(value);
}
function offrampEstimateNote(job) {
  if (job.estimateFiatMinor !== null && job.estimateFiatMinor !== undefined) {
    return "Estimated: about " + job.fiatCurrency + " " + fiatMinor(job.estimateFiatMinor) +
      ". This is an estimate from the exchange's current quote. The final amount is set by the market price when your sale executes, minus the exchange's fees.";
  }
  return "No live quote from your exchange right now, so no estimate is shown. The final amount is set by the market price when your sale executes, minus the exchange's fees.";
}
function offrampFinalNote(job) {
  const fees = (job.tradingFeeFiatMinor || 0) + (job.withdrawalFeeFiatMinor || 0);
  let move = null;
  if (job.estimateFiatMinor !== null && job.estimateFiatMinor !== undefined &&
      job.grossFiatMinor !== null && job.grossFiatMinor !== undefined &&
      job.estimateFeeMinor !== null && job.estimateFeeMinor !== undefined) {
    move = (job.grossFiatMinor - job.estimateFeeMinor) - job.estimateFiatMinor;
  }
  const diff = (job.estimateFiatMinor !== null && job.estimateFiatMinor !== undefined)
    ? job.finalFiatMinor - job.estimateFiatMinor : null;
  return "Final: " + job.fiatCurrency + " " + fiatMinor(job.finalFiatMinor) +
    ". Difference from the estimate: " + (diff === null ? "no estimate was shown" : job.fiatCurrency + " " + fiatMinor(diff)) +
    " — market movement " + (move === null ? "not separable from the quote" : job.fiatCurrency + " " + fiatMinor(move)) +
    ", exchange fees " + job.fiatCurrency + " " + fiatMinor(fees) +
    " (trading fee " + job.fiatCurrency + " " + fiatMinor(job.tradingFeeFiatMinor) +
    ", withdrawal fee " + job.fiatCurrency + " " + fiatMinor(job.withdrawalFeeFiatMinor) +
    "). SweepRoute charged no fee on this conversion.";
}
function offrampJobPanel(job, projectId, msg) {
  const box = el("div", { class: "ledger" });
  const stageIdx = OFFRAMP_STAGES.findIndex(([key]) => key === job.stage);
  OFFRAMP_STAGES.forEach(([key, label], idx) => {
    let side = "waiting";
    if (job.failedStage) side = key === job.failedStage ? "stopped" : (idx < stageIdx ? "done" : "waiting");
    else if (job.stage === "completed" || idx < stageIdx) side = "done";
    else if (key === job.stage) side = "current";
    box.appendChild(ledgerRow(label, key === job.failedStage ? "Stopped here." : null, statusBadge(side === "done" ? "complete" : side === "stopped" ? "failed" : "pending")));
  });
  const rows = el("div", { class: "ledger" });
  rows.appendChild(ledgerRow("Amount", formatTokenUnits(String(job.amountMinor), job.decimals || 6) + " " + job.asset + " on " + job.network, null));
  rows.appendChild(ledgerRow("Exchange deposit address", job.depositAddress, null));
  if (job.transferTxHash) rows.appendChild(ledgerRow("Transfer transaction", job.transferTxHash, null));
  if (job.exchangeDepositId) rows.appendChild(ledgerRow("Exchange deposit", job.exchangeDepositId, null));
  if (job.creditedAmountMinor !== null && job.creditedAmountMinor !== undefined) {
    rows.appendChild(ledgerRow("Credited", formatTokenUnits(String(job.creditedAmountMinor), job.decimals || 6) + " " + job.asset, null));
  }
  if (job.sellOrderId) rows.appendChild(ledgerRow("Sell order", job.sellOrderId, null));
  if (job.grossFiatMinor !== null && job.grossFiatMinor !== undefined) {
    rows.appendChild(ledgerRow("Sale gross", job.fiatCurrency + " " + fiatMinor(job.grossFiatMinor), null));
    rows.appendChild(ledgerRow("Exchange trading fee", job.fiatCurrency + " " + fiatMinor(job.tradingFeeFiatMinor), null));
  }
  if (job.withdrawalId) rows.appendChild(ledgerRow("Bank payout", job.withdrawalId, null));
  if (job.withdrawalFeeFiatMinor !== null && job.withdrawalFeeFiatMinor !== undefined) {
    rows.appendChild(ledgerRow("Exchange withdrawal fee", job.fiatCurrency + " " + fiatMinor(job.withdrawalFeeFiatMinor), null));
  }
  box.appendChild(rows);
  if (job.failedStage) {
    box.appendChild(el("div", { class: "notice" }, [
      document.createTextNode("Stopped at " + offrampStageLabel(job.failedStage) + ": " + (job.failureReason || "the exchange gave no reason") +
        ". Your money is " + offrampMoneyLocation(job) + ". Nothing further will happen on this job. A new conversion starts a new job."),
    ]));
  } else if (job.stage === "completed") {
    box.appendChild(el("p", { class: "muted small", text: offrampFinalNote(job) }));
  } else {
    box.appendChild(el("p", { class: "muted small", text: offrampEstimateNote(job) }));
  }
  if (msg) box.appendChild(msg);
  return box;
}
async function signOfframpTransfer(projectId, job, transfer, msg) {
  if (!window.ethereum || typeof window.ethereum.request !== "function") {
    msg.textContent = "No browser wallet found. Open this page in the browser that holds the wallet which owns this contract wallet.";
    return;
  }
  try {
    const accounts = await window.ethereum.request({ method: "eth_requestAccounts" });
    const from = accounts && accounts[0];
    if (!from) throw new Error("No wallet account selected");
    const chainHex = "0x" + Number(transfer.chainId).toString(16);
    try {
      await window.ethereum.request({ method: "wallet_switchEthereumChain", params: [{ chainId: chainHex }] });
    } catch (swErr) {
      msg.textContent = "Switch your wallet to the chain of this wallet, then try again.";
      return;
    }
    const txHash = await window.ethereum.request({
      method: "eth_sendTransaction",
      params: [{ from, to: transfer.walletAddress, data: transfer.calldata, value: "0x0" }],
    });
    msg.textContent = "Transfer signed and sent. Transaction: " + txHash;
    const r = await post("/api/projects/" + encodeURIComponent(projectId) + "/offramp/jobs/" + encodeURIComponent(job.id) + "/transfer", { txHash });
    clear(msg);
    msg.appendChild(el("p", { class: "muted small", text: "Transfer recorded. The conversion now continues on its own; watch it under Conversions." }));
    return r.job;
  } catch (err) {
    msg.textContent = "The transfer was cancelled or failed: " + (err && err.message ? err.message : err);
    return null;
  }
}
async function pageWalletBalance(main) {
  await reloadCore();
  main.appendChild(el("div", { class: "notice" }, [
    el("strong", { text: "Convert to bank — " }),
    document.createTextNode("sends your USDT or USDC to your own exchange account, sells it, and pays the fiat to your registered bank account. SweepRoute charges no fee on this conversion. The exchange charges its own fees, shown itemised on the job."),
  ]));
  const sel = projectSelect("offramp-project");
  const connBox = el("div", {});
  const listBox = el("div", {});
  main.appendChild(panel("Wallet balance", "Your contract wallet balances, read from the chain. Pick the merchant whose balance to convert.", [
    el("label", {}, ["Merchant ", sel]), connBox, listBox,
  ]));
  const load = async () => {
    clear(connBox); clear(listBox);
    const projectId = sel.value;
    if (!projectId) { listBox.appendChild(emptyNote("No active merchant yet. Add one first.")); return; }
    try {
      const conn = await api("/api/projects/" + encodeURIComponent(projectId) + "/offramp/connection").catch(() => null);
      if (conn && conn.connection) {
        const c = conn.connection;
        connBox.appendChild(el("p", { class: "muted small", text: "Exchange connection: " + c.exchangeProfile + " · sells to " + c.fiatCurrency + " · bank account entry " + c.bankWalletEntryId + " · sell rule " + c.sellRule + " · status " + c.status }));
        if (c.pendingChange) {
          const pMsg = el("div", { role: "status" });
          const cooling = c.pendingChange.effectiveAt
            ? "It has been approved and is cooling: it takes effect at " + new Date(c.pendingChange.effectiveAt * 1000).toLocaleString() + ". Conversions keep using the current bank account until then."
            : "It is waiting for a second project member to approve it. The person who proposed it cannot approve it. After approval, a cooling period runs before it takes effect.";
          connBox.appendChild(el("p", { class: "muted small", text: "A bank or key change is pending. " + cooling }));
          connBox.appendChild(el("div", { class: "btn-row" }, [
            el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Approve the change (second member)",
              onclick: async () => {
                try {
                  await post("/api/projects/" + encodeURIComponent(projectId) + "/offramp/connection/approve-change");
                  pMsg.appendChild(el("p", { class: "muted small", text: "Approved. The cooling period has started; the change takes effect when it ends." }));
                  await load();
                } catch (err) { pMsg.appendChild(errorNote(err)); }
              } }),
            el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Cancel the change",
              onclick: async () => {
                try {
                  await post("/api/projects/" + encodeURIComponent(projectId) + "/offramp/connection/cancel-change");
                  pMsg.appendChild(el("p", { class: "muted small", text: "Change cancelled. The current bank account and key stay in force." }));
                  await load();
                } catch (err) { pMsg.appendChild(errorNote(err)); }
              } }),
          ]));
          connBox.appendChild(pMsg);
        }
      } else {
        connBox.appendChild(el("p", { class: "muted small", text: "No exchange connection is set up for this merchant yet. Set one up below before converting." }));
      }
      const { balances } = await api("/api/projects/" + encodeURIComponent(projectId) + "/offramp/balances");
      if (!balances || !balances.length) { listBox.appendChild(emptyNote("No active stablecoin wallets are registered for this merchant.")); return; }
      const rows = el("div", { class: "ledger" });
      balances.forEach((b) => {
        const msg = el("div", { role: "status" });
        const dec = b.decimals === null || b.decimals === undefined ? 6 : b.decimals;
        const availText = b.availableBalanceMinor === null || b.availableBalanceMinor === undefined
          ? "Unavailable" : formatTokenUnits(String(b.availableBalanceMinor), dec);
        const rawText = b.rawBalanceMinor === null || b.rawBalanceMinor === undefined
          ? "Unavailable" : formatTokenUnits(String(b.rawBalanceMinor), dec);
        const main2 = el("div", { class: "ledger-main" }, [
          el("div", { class: "ledger-title", text: b.asset + " on " + b.network }),
          el("div", { class: "ledger-sub wrap", text: "Wallet " + b.walletAddress }),
          el("div", { class: "ledger-sub", text: "Available to convert: " + availText + " " + b.asset + " · Raw balance: " + rawText + " " + b.asset }),
          el("div", { class: "ledger-sub", text: b.note || "" }),
        ]);
        const amountInput = el("input", { type: "text", inputmode: "decimal", placeholder: "Amount, e.g. 25.5", "aria-label": "Amount to convert" });
        const pctSel = el("select", { "aria-label": "Percent of available balance" }, [
          el("option", { value: "", text: "or percent…" }),
          el("option", { value: "25", text: "25%" }),
          el("option", { value: "50", text: "50%" }),
          el("option", { value: "100", text: "100%" }),
        ]);
        const convertBtn = el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Convert to bank",
          onclick: async () => {
            clear(msg);
            const body = { walletEntryId: b.entryId };
            if (pctSel.value) body.percent = Number(pctSel.value);
            else {
              const minor = toMinorUnits(amountInput.value, dec);
              if (minor === null) { msg.appendChild(el("p", { class: "err", text: "Enter an amount with at most " + dec + " decimal places, or pick a percent." })); return; }
              body.amountMinor = minor;
            }
            try {
              convertBtn.disabled = true;
              const r = await post("/api/projects/" + encodeURIComponent(projectId) + "/offramp/jobs", body);
              const job = r.job;
              msg.appendChild(el("p", { class: "muted small", text: offrampEstimateNote(job) }));
              msg.appendChild(el("p", { class: "muted small", text: "One signature is needed: your contract wallet only lets its owner key move money, so sign with the account that owns the contract wallet — the contract itself refuses any other account. Your browser wallet signs the transfer to your exchange deposit address. This node never holds keys." }));
              const signBtn = el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Sign the transfer in your wallet",
                onclick: async () => {
                  signBtn.disabled = true;
                  const updated = await signOfframpTransfer(projectId, job, r.transfer, msg);
                  if (updated) go("conversions");
                } });
              msg.appendChild(signBtn);
            } catch (err) {
              convertBtn.disabled = false;
              msg.appendChild(errorNote(err));
            }
          } });
        main2.appendChild(el("div", { class: "btn-row" }, [amountInput, pctSel, convertBtn]));
        main2.appendChild(msg);
        rows.appendChild(el("div", { class: "ledger-row" }, [main2]));
      });
      listBox.appendChild(rows);
    } catch (err) { listBox.appendChild(errorNote(err)); }
  };
  sel.addEventListener("change", load);
  await load();
  // Connection setup / edit form.
  const formBox = el("div", {});
  const cForm = el("form", {});
  const cMsg = el("div", { role: "status" });
  const fProfile = textInput("exchangeProfile", { placeholder: "Profile name, e.g. bitoasis-sandbox", required: "required" });
  const fBase = textInput("baseUrl", { placeholder: "https://sandbox exchange API base URL", required: "required" });
  const fKey = textInput("apiKeyRef", { placeholder: "secret:// reference of the trade-only key", required: "required" });
  const fBankEntry = textInput("bankWalletEntryId", { placeholder: "Wallet-registry entry id of your bank account", required: "required" });
  const fBankId = textInput("exchangeBankId", { placeholder: "The same account's id at the exchange", required: "required" });
  const fCurrency = textInput("fiatCurrency", { placeholder: "AED", required: "required" });
  const fRule = el("select", { name: "sellRule" }, [
    el("option", { value: "market", text: "Sell at market" }),
    el("option", { value: "limit", text: "Limit — never below my floor rate" }),
  ]);
  const fFloor = textInput("limitFloorRate", { placeholder: "Floor rate, for the limit rule only" });
  cForm.appendChild(el("div", { class: "form-grid" }, [
    field("Exchange profile", fProfile), field("Exchange API base URL", fBase),
    field("API key reference", fKey), field("Bank account registry entry", fBankEntry),
    field("Bank account id at the exchange", fBankId), field("Fiat currency", fCurrency),
    field("Sell rule", fRule), field("Limit floor rate", fFloor),
  ]));
  cForm.appendChild(el("p", { class: "muted small", text: "Use a trade-only API key from your own exchange account: it must not be able to withdraw crypto to outside addresses, and its fiat withdrawals must be locked to your one registered bank account where the exchange supports that lock. The key itself is never typed here — store it in the node's secret manager and give only its secret:// reference. Check the exchange's deposit networks before converting: at least one large AED exchange lists BSC and Base as unsupported deposit networks in one document while announcing support in another, so confirm your coin and network on the exchange's own deposit page first." }));
  cForm.appendChild(el("button", { class: "btn btn-primary", type: "submit", text: "Save exchange connection" }));
  cForm.appendChild(cMsg);
  cForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(cMsg);
    const projectId = sel.value;
    if (!projectId) { cMsg.appendChild(el("p", { class: "err", text: "Pick a merchant first." })); return; }
    try {
      const body = {
        exchangeProfile: fProfile.value.trim(), baseUrl: fBase.value.trim(), apiKeyRef: fKey.value.trim(),
        bankWalletEntryId: fBankEntry.value.trim(), exchangeBankId: fBankId.value.trim(),
        fiatCurrency: fCurrency.value.trim().toUpperCase(), sellRule: fRule.value,
        limitFloorRate: fFloor.value.trim() || null, dailyCapMinor: null,
      };
      const r = await api("/api/projects/" + encodeURIComponent(projectId) + "/offramp/connection", { method: "PUT", body: JSON.stringify(body) });
      cMsg.appendChild(el("p", { class: "muted small", text: r.connection.pendingChange
        ? "Saved. The bank or key change is proposed, not active: it needs a second project member's approval and then a cooling period before conversions can use it."
        : "Exchange connection saved." }));
      await load();
    } catch (err) { cMsg.appendChild(errorNote(err)); }
  });
  formBox.appendChild(panel("Exchange connection", "The merchant's own exchange account. A changed bank account or key never applies at once.", [cForm]));
  main.appendChild(formBox);
}
/* Whop card payments page (feature `fiat-whop`, CONTRACTS C39).
 *
 * The page renders the disclosure text RETURNED BY THE API
 * (never a copy kept here), shows Whop's published fees
 * separately from SweepRoute's fee, and never calls Whop a
 * stablecoin settlement: Whop settles to the merchant's bank.
 * The category list mirrors the backend vocabulary; the
 * backend is the judge — a refused category comes back as an
 * error with Whop's reason, shown as-is.
 */

const WHOP_CATEGORIES = [
  ["software", "Software and digital tools"],
  ["courses", "Online courses"],
  ["paid_community", "Paid community or membership"],
  ["coaching", "Coaching and consulting"],
  ["templates", "Templates and digital downloads"],
  ["trading_education", "Trading education (no signals-to-trade service, no fund handling)"],
  ["digital_goods", "Other digital goods"],
  ["subscriptions", "Subscriptions"],
  ["other", "Something else (Whop does not name it — see the warning after you connect)"],
  ["adult", "Adult content or services — Whop refuses this"],
  ["gambling_platform", "A gambling platform that takes wagers — Whop refuses this"],
  ["crypto_asset_sales", "Selling crypto or NFTs — Whop refuses this"],
  ["staking_yield_mining", "Staking, yield or cloud mining — Whop refuses this"],
  ["cannabis_cbd", "Cannabis or CBD — Whop refuses this"],
  ["alcohol_tobacco_vape", "Alcohol, tobacco or vapes — Whop refuses this"],
  ["prop_trading", "A prop-trading firm — Whop refuses this"],
  ["debt_lending", "Debt or lending services — Whop refuses this"],
  ["mlm", "Multi-level marketing — Whop refuses this"],
  ["lifetime_access", "Lifetime-access offers — Whop refuses this"],
];

async function pageWhop(main) {
  await reloadCore();
  const sel = projectSelect("whop-project");
  const box = el("div", {});
  main.appendChild(panel("Whop card payments", "Customers pay by card through your own Whop account, inside your checkout. Whop settles to your bank account — not in stablecoin.", [
    el("label", {}, ["Merchant ", sel]), box,
  ]));
  const load = async () => {
    const projectId = sel.value;
    clear(box);
    if (!projectId) { box.appendChild(emptyNote("No active merchant yet. Add one first.")); return; }
    try {
      const view = await api("/api/projects/" + encodeURIComponent(projectId) + "/whop/connection");
      if (!view.connection) {
        box.appendChild(whopConnectForm(projectId, view, load));
        return;
      }
      box.appendChild(whopConnectionPanel(projectId, view, load));
      const { sessions } = await api("/api/projects/" + encodeURIComponent(projectId) + "/whop/sessions");
      box.appendChild(whopSessionsPanel(projectId, sessions || [], load));
      const { events } = await api("/api/projects/" + encodeURIComponent(projectId) + "/whop/ledger");
      if (events && events.length) box.appendChild(whopLedgerPanel(events));
    } catch (err) { box.appendChild(errorNote(err)); }
  };
  sel.addEventListener("change", load);
  await load();
}

function whopConnectForm(projectId, view, reload) {
  const account = el("input", { type: "text", placeholder: "biz_… (your Whop account id)" });
  const apiKeyRef = el("input", { type: "text", placeholder: "secret://file/… (your Whop API key, stored in the secret manager)" });
  const webhookSecretRef = el("input", { type: "text", placeholder: "secret://file/… (the ws_… webhook secret, stored in the secret manager)" });
  const category = el("select", {}, WHOP_CATEGORIES.map(([value, label]) => el("option", { value, text: label })));
  const ack = el("input", { type: "checkbox" });
  const note = el("p", {});
  const submit = el("button", { text: "Connect my Whop account" });
  submit.addEventListener("click", async () => {
    clear(note);
    try {
      const result = await post("/api/projects/" + encodeURIComponent(projectId) + "/whop/connect", {
        accountId: account.value.trim(),
        apiKeyRef: apiKeyRef.value.trim(),
        webhookSecretRef: webhookSecretRef.value.trim(),
        category: category.value,
        termsAcknowledged: ack.checked,
      });
      if (result.connection && result.connection.categoryNote) {
        note.appendChild(el("p", { text: result.connection.categoryNote }));
      }
      await reload();
    } catch (err) { note.appendChild(errorNote(err)); }
  });
  return panel("Connect Whop", "You connect your own Whop account. SweepRoute never sees your key: you put the key and the webhook secret into this node's secret manager yourself and paste only the secret:// references here. Before connecting, register this node's webhook in your Whop Developer settings: the URL ends with /api/whop/webhook/ plus the connection id you get after connecting, with the payment, refund and dispute events switched on.", [
    el("pre", { class: "whop-disclosure", text: view.disclosure || "" }),
    el("p", { text: "Whop's published fees: cards " + view.publishedFees.cardDomestic + " (" + view.publishedFees.cardInternationalExtra + " international, " + view.publishedFees.currencyConversionExtra + " currency conversion), disputes " + view.publishedFees.disputeFee + ". Settlement: " + view.publishedFees.settlement + ". Whop's fees are separate from SweepRoute's fee." }),
    el("label", {}, ["Whop account id ", account]),
    el("label", {}, ["API key reference ", apiKeyRef]),
    el("label", {}, ["Webhook secret reference ", webhookSecretRef]),
    el("label", {}, ["What do you sell? ", category]),
    el("label", {}, [ack, " I have read the Whop terms above and I accept them for my own Whop account."]),
    submit, note,
  ]);
}

function whopConnectionPanel(projectId, view, reload) {
  const connection = view.connection;
  const disconnect = el("button", { text: "Disconnect Whop" });
  disconnect.addEventListener("click", async () => {
    try {
      await post("/api/projects/" + encodeURIComponent(projectId) + "/whop/disconnect", {});
      await reload();
    } catch (err) { /* the reload below re-reads state */ await reload(); }
  });
  const children = [
    el("p", { text: "Account " + connection.accountId + " · category " + connection.category + " · status " + connection.status }),
    el("p", { text: "Webhook URL for your Whop Developer settings: /api/whop/webhook/" + connection.id }),
  ];
  if (connection.categoryNote) children.push(el("p", { text: connection.categoryNote }));
  if (connection.termsVersion !== view.disclosureVersion) {
    children.push(el("p", { text: "The Whop terms disclosure has changed. Disconnect and connect again to read and accept the current version; new checkouts are paused until you do." }));
  }
  children.push(disconnect);
  return panel("Connected to Whop", "Whop settles your card payments to your bank. Whop's fees are Whop's; SweepRoute's fee is separate and unchanged.", children);
}

function whopSessionsPanel(projectId, sessions, reload) {
  if (!sessions.length) return emptyNote("No Whop checkouts yet. A session appears here when a customer chooses card payment at checkout.");
  const rows = sessions.map((session) => {
    const children = [
      el("p", { text: (session.amountMinor / 100).toFixed(2) + " " + session.currency + " · " + session.status + (session.whopPaymentId ? " · " + session.whopPaymentId : "") }),
    ];
    if (session.status === "paid" || session.status === "dispute_won") {
      const refund = el("button", { text: "Refund in full" });
      refund.addEventListener("click", async () => {
        try {
          await post("/api/projects/" + encodeURIComponent(projectId) + "/whop/sessions/" + encodeURIComponent(session.id) + "/refund", {});
        } catch (err) { /* state is re-read below */ }
        await reload();
      });
      children.push(refund);
    }
    if (session.status === "needs_review") {
      children.push(el("p", { text: "Needs a human look: Whop reported an amount that does not match the invoice. Nothing was auto-confirmed." }));
    }
    if (session.status === "fee_owed") {
      children.push(el("p", { text: "Fee owed: the customer paid, but SweepRoute's platform fee could not be collected from the fee wallet, so this payment is not confirmed yet. Top up the fee wallet \u2014 Whop's automatic retry completes the confirmation once the fee pull succeeds." }));
    }
    return el("div", {}, children);
  });
  return panel("Whop sessions", "One row per card checkout. Disputes and refunds appear in the ledger below.", rows);
}

function whopLedgerPanel(events) {
  const labels = {
    refund: "Refund",
    dispute_opened: "Dispute opened",
    dispute_updated: "Dispute update",
    dispute_won: "Dispute won",
    dispute_lost: "Dispute lost — the money is gone; Whop issues no refund record for a lost dispute",
    dispute_alert: "Early dispute alert",
  };
  const rows = events.map((event) => el("p", {
    text: (labels[event.kind] || event.kind)
      + (event.amountMinor != null ? " · " + (event.amountMinor / 100).toFixed(2) + " " + (event.currency || "") : "")
      + (event.disputeStatus ? " · " + event.disputeStatus : "")
      + " · " + event.createdAt,
  }));
  return panel("Refunds and disputes at Whop", "First-class ledger states. A dispute does not rewrite the invoice; this ledger is the record.", rows);
}

async function pageConversions(main) {
  await reloadCore();
  const sel = projectSelect("offramp-conversions-project");
  const listBox = el("div", {});
  main.appendChild(panel("Conversions", "One-click conversions to the merchant's bank account, stage by stage. This page refreshes itself while a conversion is running.", [
    el("label", {}, ["Merchant ", sel]), listBox,
  ]));
  const load = async () => {
    const projectId = sel.value;
    if (!projectId) { clear(listBox); listBox.appendChild(emptyNote("No active merchant yet. Add one first.")); return; }
    try {
      const { jobs } = await api("/api/projects/" + encodeURIComponent(projectId) + "/offramp/jobs");
      clear(listBox);
      if (!jobs || !jobs.length) { listBox.appendChild(emptyNote("No conversions yet. Start one from Wallet balance.")); return; }
      jobs.forEach((job) => {
        listBox.appendChild(el("h3", { text: formatTokenUnits(String(job.amountMinor), job.decimals || 6) + " " + job.asset + " → " + job.fiatCurrency + " · " + offrampStageLabel(job.failedStage || job.stage) }));
        listBox.appendChild(offrampJobPanel(job, projectId, null));
      });
      const active = jobs.some((j) => !j.failedStage && j.stage !== "completed" && j.stage !== "awaiting_transfer");
      if (active && document.contains(listBox)) {
        setTimeout(() => { if (document.contains(listBox)) load(); }, 15000);
      }
    } catch (err) { clear(listBox); listBox.appendChild(errorNote(err)); }
  };
  sel.addEventListener("change", load);
  await load();
}

/* ---------- Connect: API keys, webhooks, deliveries ---------- */
async function pageApiKeys(main) {
  await reloadCore();
  const rows = el("div", { class: "ledger" });
  if (!state.projects.length) rows.appendChild(emptyNote("No merchants yet. Add a merchant to get an API key."));
  state.projects.forEach((p) => {
    const msg = el("div", { role: "status" });
    rows.appendChild(el("div", { class: "ledger-row" }, [
      el("div", { class: "ledger-main" }, [
        el("div", { class: "ledger-title", text: p.name }),
        el("div", { class: "ledger-sub", text: p.disabledAt
          ? "Merchant removed. This key can no longer create invoices."
          : "Key is active. The key itself is never shown again; rotate it to get a new one." }),
        el("div", { class: "btn-row" }, [
          el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Rotate API key",
            onclick: async () => {
              if (!window.confirm("Rotate the API key for " + p.name + "? The old key stops working at once.")) return;
              try {
                const r = await post("/api/projects/" + encodeURIComponent(p.id) + "/api-key/rotate");
                clear(msg);
                msg.appendChild(el("div", { class: "secret-once" }, [
                  el("strong", { text: "Save this new key now. It is shown once only." }),
                  el("p", { class: "wrap", text: r.apiKey }),
                ]));
              } catch (err) { clear(msg); msg.appendChild(el("p", { class: "err", text: err.message })); }
            } }),
        ]),
        msg,
      ]),
      el("div", { class: "ledger-side" }, [statusBadge(p.disabledAt ? "cancelled" : "live")]),
    ]));
  });
  main.appendChild(panel("API keys", "One key per merchant project. Only a fingerprint of the key is stored on this node.", [rows]));
  main.appendChild(panel("Merchant invoice API",
    "A merchant creates invoices from their own system by sending their API key to this node. They never talk to the cloud.",
    [el("div", { class: "ledger" }, [
      ledgerRow("Create invoice", "POST /api/v1/invoices with header X-API-Key and a body with chainId, orderId and baseAmount in smallest units.", null),
      ledgerRow("Checkout page", "The reply gives a checkout link with QR code for the customer.", null),
      ledgerRow("Removed merchant", "A removed merchant key is refused, so no new invoices can be created.", null),
    ])]));
}

async function pageWebhooks(main) {
  await reloadCore();
  const sel = projectSelect("wh-project", true);
  const msg = el("div", { role: "status" });
  const form = el("form", {}, [
    field("Merchant project", sel),
    field("Webhook address", textInput("webhookUrl", { type: "url", placeholder: "https://example.com/webhooks/sweeproute" })),
    el("p", { class: "muted small", text: "Leave the address empty and save to clear it. Saving with a new secret shows the secret once. The merchant checks the signature before trusting a message, and a duplicate message completes the order only once." }),
    el("div", { class: "btn-row" }, [
      el("button", { class: "btn btn-primary", type: "submit", text: "Save webhook address" }),
      el("button", { class: "btn btn-ghost", type: "button", text: "Save and rotate secret", id: "wh-rotate" }),
    ]),
    msg,
  ]);
  const save = async (rotate) => {
    if (!sel.value) { clear(msg); msg.appendChild(el("p", { class: "err", text: "Add a merchant first." })); return; }
    const url = form.querySelector("[name=webhookUrl]").value.trim();
    try {
      const res = await api("/api/projects/" + encodeURIComponent(sel.value) + "/webhook", {
        method: "PUT",
        body: JSON.stringify({ webhookUrl: url || null, rotateSecret: rotate }),
      });
      clear(msg);
      msg.appendChild(el("p", { text: "Webhook saved for " + res.project.name + "." }));
      if (res.webhookSecret) {
        msg.appendChild(el("div", { class: "secret-once" }, [
          el("strong", { text: "Save this webhook secret now. It is shown once only." }),
          el("p", { class: "wrap", text: res.webhookSecret }),
        ]));
      }
      await reloadCore();
    } catch (err) { clear(msg); msg.appendChild(el("p", { class: "err", text: err.message })); }
  };
  form.addEventListener("submit", (e) => { e.preventDefault(); save(false); });
  form.querySelector("#wh-rotate").addEventListener("click", () => save(true));
  const rows = el("div", { class: "ledger" });
  state.projects.forEach((p) => rows.appendChild(ledgerRow(p.name,
    p.webhookUrl ? "Sending to " + p.webhookUrl : "No webhook address set yet.",
    statusBadge(p.webhookUrl ? "live" : "pending"))));
  main.appendChild(panel("Webhooks", "This node tells the merchant system when an invoice is paid.", [rows]));
  main.appendChild(panel("Change webhook", null, [form]));
}

async function pageDeliveries(main) {
  await reloadCore();
  const box = panel("Webhook deliveries", "Every message sent to a merchant, and whether it arrived.", [emptyNote("Loading deliveries.")]);
  main.appendChild(box);
  try {
    const { deliveries } = await api("/api/webhooks/deliveries");
    clear(box); box.appendChild(el("h2", { text: "Webhook deliveries" }));
    if (!deliveries || !deliveries.length) { box.appendChild(emptyNote("No webhook messages yet. They appear when an invoice is paid.")); return; }
    const msg = el("p", { class: "muted small", role: "status" });
    const rows = el("div", { class: "ledger" });
    deliveries.forEach((d) => {
      const project = state.projects.find((x) => x.id === d.projectId);
      const actions = el("div", { class: "btn-row" });
      if (d.status === "failed") {
        actions.appendChild(el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Retry delivery",
          onclick: async () => {
            try { await post("/api/webhooks/deliveries/" + encodeURIComponent(d.id) + "/retry"); go("deliveries"); }
            catch (err) { msg.textContent = err.message; }
          } }));
      }
      rows.appendChild(el("div", { class: "ledger-row" }, [
        el("div", { class: "ledger-main" }, [
          el("div", { class: "ledger-title", text: String(d.eventType || "event").replace(/_/g, " ") + (project ? " for " + project.name : "") }),
          el("div", { class: "ledger-sub", text: "Tries: " + d.attempts +
            (d.lastHttpStatus ? ". Last reply code " + d.lastHttpStatus + "." : ".") +
            (d.lastError ? " Last problem: " + d.lastError : "") }),
          actions,
        ]),
        el("div", { class: "ledger-side" }, [statusBadge(d.status)]),
      ]));
    });
    box.appendChild(rows); box.appendChild(msg);
  } catch (err) { box.appendChild(errorNote(err)); }
}

/* ---------- Admin: users, security, settings, merchant view ---------- */
async function pageUsers(main) {
  const box = panel("Users", "People who can sign in to this node.", [emptyNote("Loading users.")]);
  main.appendChild(box);
  try {
    const { users } = await api("/api/users");
    clear(box); box.appendChild(el("h2", { text: "Users" }));
    const rows = el("div", { class: "ledger" });
    (users || []).forEach((u) => rows.appendChild(ledgerRow(u.email,
      (ROLE_LABEL[u.role] || u.role) + ". Two-factor " + (u.totpEnabled ? "is on." : "is off."),
      statusBadge(u.totpEnabled ? "live" : "pending"))));
    box.appendChild(rows);
  } catch (err) {
    clear(box); box.appendChild(el("h2", { text: "Users" }));
    box.appendChild(el("p", { class: "muted", text: err.status === 403
      ? "Only the root owner or an operator admin can see the user list. Your role cannot."
      : "Could not load users: " + err.message }));
  }
  const msg = el("p", { class: "muted small", role: "status" });
  const form = el("form", {}, [
    field("Email", textInput("email", { type: "email", required: "required" })),
    field("First password, at least 12 characters", textInput("password", { type: "password", required: "required", minlength: "12", autocomplete: "new-password" })),
    field("Role", (() => el("select", { name: "role" }, [
      el("option", { value: "operator_admin", text: "Operator admin" }),
      el("option", { value: "merchant_admin", text: "Merchant admin" }),
      el("option", { value: "project_lead", text: "Project lead" }),
      el("option", { value: "viewer", text: "Viewer, read only" }),
    ]))()),
    el("p", { class: "muted small", text: "Give the first password to the person in a safe way. They should change it under Security after signing in." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Invite user" }),
    msg,
  ]);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(form).entries());
    try {
      await post("/api/users", fd);
      msg.textContent = "User invited. They can sign in now with the first password.";
      form.reset(); go("users");
    } catch (err) { msg.textContent = err.message; }
  });
  main.appendChild(panel("Invite user", "Only the root owner or an operator admin can invite.", [form]));
}

async function pageSecurity(main) {
  const user = state.user || {};
  main.appendChild(panel("Your sign in", null, [el("div", { class: "ledger" }, [
    ledgerRow("Email", user.email || "Signed in on this device", null),
    ledgerRow("Role", ROLE_LABEL[user.role] || "Role shown after a fresh sign in", null),
    ledgerRow("Two-factor", user.totpEnabled ? "Two-factor is on." : "Two-factor is off. Turn it on below.", statusBadge(user.totpEnabled ? "live" : "pending")),
  ])]));
  /* Change password */
  const pwMsg = el("p", { class: "muted small", role: "status" });
  const pwForm = el("form", {}, [
    field("Current password", textInput("currentPassword", { type: "password", required: "required", autocomplete: "current-password" })),
    field("New password, at least 12 characters", textInput("newPassword", { type: "password", required: "required", minlength: "12", autocomplete: "new-password" })),
    el("p", { class: "muted small", text: "Changing the password ends every session, including this one. Sign in again with the new password." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Change password" }),
    pwMsg,
  ]);
  pwForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(pwForm).entries());
    try {
      const r = await post("/api/auth/change-password", fd);
      pwMsg.textContent = r.message;
      setTimeout(() => doLogout(false), 1200);
    } catch (err) { pwMsg.textContent = err.message; }
  });
  main.appendChild(panel("Change password", null, [pwForm]));
  /* Two-factor setup, verify, disable */
  const totpMsg = el("p", { class: "muted small", role: "status" });
  const secretBox = el("div", { class: "secret-once hidden" });
  const verifyForm = el("form", { class: "hidden" }, [
    field("Six-digit code from your authenticator app", textInput("code", { maxlength: "6", pattern: "[0-9]{6}", inputmode: "numeric", required: "required" })),
    el("button", { class: "btn btn-primary", type: "submit", text: "Verify and turn on two-factor" }),
  ]);
  const setupForm = el("form", {}, [
    field("Current password", textInput("password", { type: "password", required: "required", autocomplete: "current-password" })),
    field("Current six-digit code, only if two-factor is already on", textInput("currentCode", { maxlength: "6", pattern: "[0-9]{6}", inputmode: "numeric" })),
    el("button", { class: "btn btn-ghost", type: "submit", text: "Set up two-factor" }),
  ]);
  setupForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(setupForm).entries());
    const body = { password: fd.password };
    if (fd.currentCode) body.currentCode = fd.currentCode;
    try {
      const res = await post("/api/auth/totp/setup", body);
      clear(secretBox);
      secretBox.appendChild(el("strong", { text: "Save this secret in your authenticator app now." }));
      secretBox.appendChild(el("p", { class: "wrap", text: res.base32Secret }));
      secretBox.classList.remove("hidden");
      verifyForm.classList.remove("hidden");
      totpMsg.textContent = "Then enter the six-digit code below to finish.";
    } catch (err) { totpMsg.textContent = err.message; }
  });
  verifyForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(verifyForm).entries());
    try {
      await post("/api/auth/totp/verify", { code: fd.code });
      totpMsg.textContent = "Two-factor is on. A fresh six-digit code is needed at every sign in.";
      if (state.user) state.user.totpEnabled = true;
      secretBox.classList.add("hidden"); verifyForm.classList.add("hidden");
    } catch (err) { totpMsg.textContent = err.message; }
  });
  const disableForm = el("form", {}, [
    field("Current password", textInput("password", { type: "password", required: "required", autocomplete: "current-password" })),
    field("Six-digit code", textInput("code", { maxlength: "6", pattern: "[0-9]{6}", inputmode: "numeric", required: "required" })),
    el("button", { class: "btn btn-danger", type: "submit", text: "Turn off two-factor" }),
  ]);
  disableForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = Object.fromEntries(new FormData(disableForm).entries());
    try {
      await post("/api/auth/totp/disable", fd);
      totpMsg.textContent = "Two-factor is off.";
      if (state.user) state.user.totpEnabled = false;
    } catch (err) { totpMsg.textContent = err.message; }
  });
  main.appendChild(panel("Two-factor sign in", "A six-digit code from an authenticator app, on top of your password.",
    [setupForm, secretBox, verifyForm, totpMsg]));
  main.appendChild(panel("Turn off two-factor", "You need your password and a fresh code. Think twice before turning it off.", [disableForm]));
}

async function pageSettings(main) {
  await reloadCore();
  const tenant = (state.overview && state.overview.tenant) || {};
  const themeBtn = el("button", { class: "btn btn-ghost", type: "button", text: "Switch light or dark theme",
    onclick: () => $("theme-btn").click() });
  main.appendChild(panel("Settings", null, [
    el("div", { class: "ledger" }, [
      ledgerRow("Business name", tenant.name || "Name unavailable", null),
      ledgerRow("Mode", tenant.mode || "Mode unavailable", null),
      ledgerRow("Operator fee wallet", tenant.operatorCollector || "Not set. Set it during first setup, or ask for help to change it.", null),
      ledgerRow("Platform fee", "USD 1.00 plus 1% on each payment", null),
      ledgerRow("Environment", "Testnet. No real money moves on this dashboard.", statusBadge("pending")),
      ledgerRow("Theme", "Light and dark are both supported. Your choice is remembered on this device.", themeBtn),
    ]),
    el("div", { class: "btn-row" }, [
      el("button", { class: "btn btn-ghost", type: "button", text: "Cloud link", onclick: () => go("cloud") }),
      el("button", { class: "btn btn-ghost", type: "button", text: "Backup", onclick: () => go("backup") }),
      el("button", { class: "btn btn-ghost", type: "button", text: "Security", onclick: () => go("security") }),
    ]),
  ]));
}

async function pageMerchantView(main) {
  main.appendChild(el("div", { class: "notice" }, [
    el("strong", { text: "Merchant view is planned, not built yet. " }),
    document.createTextNode("Today a merchant admin signs in to this same operator dashboard. Roles exist, but per-merchant isolation is not proven: a merchant admin can still see other projects of this business. Do not give a merchant a sign in until server isolation tests pass. Merchants can safely use their API key and webhook today."),
  ]));
  main.appendChild(panel("What the merchant view will show", "Planned screens, shown honestly until the server isolation proof exists.", [
    el("div", { class: "ledger" }, [
      ledgerRow("My invoices and checkout links", "Planned", statusBadge("planned")),
      ledgerRow("My projects and sweep settings", "Planned", statusBadge("planned")),
      ledgerRow("My API keys, webhooks and deliveries", "Planned", statusBadge("planned")),
      ledgerRow("My payout wallet and test payment", "Planned", statusBadge("planned")),
      ledgerRow("Security and settings", "Planned", statusBadge("planned")),
    ]),
  ]));
}

/* ---------- Fiat rails ---------- */
const RAIL_TITLES = {
  promptpay: "PromptPay (Thailand)", vietqr: "VietQR (Vietnam)",
  paynow: "PayNow / SGQR (Singapore)", duitnow: "DuitNow QR (Malaysia)",
  qrph: "QR Ph (Philippines)", qris: "QRIS (Indonesia)", khqr: "KHQR (Cambodia)",
  spayd: "QR Platba / SPAYD (Czechia)", paybysquare: "PAY by square (Slovakia)",
  upn: "UPN QR (Slovenia)", zbp: "Transfer QR (Poland)",
};
function railQrResult(box, r) {
  clear(box);
  const img = el("img", { class: "qr", alt: "Payment QR code" });
  img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(r.qrSvg || "");
  box.appendChild(img);
  box.appendChild(el("div", { class: "code wrap", text: r.payload || "" }));
  box.appendChild(el("p", { class: "muted small", text: r.feeReality || "" }));
  const side = [statusBadge(r.state || "awaiting")];
  if (r.expiresAtMs) side.push(el("span", { class: "muted small", text: "This code expires at " + new Date(r.expiresAtMs).toLocaleString() + ". A new code is needed after that." }));
  box.appendChild(el("div", { class: "btn-row" }, side));
}
function railDetailsResult(box, r) {
  /* The shared details-plus-reference card (SPEI first; Egypt and
     the Gulf pack reuse it): no QR, just the exact fields the payer
     copies into his own bank app, with the rail's own notes. */
  clear(box);
  const ins = r.instruction || {};
  const rows = [];
  const addRow = (label, value) => { if (value) rows.push(ledgerRow(label, value, null)); };
  addRow("Account (CLABE)", ins.clabe);
  addRow("Account (IPA)", ins.ipa);
  addRow("IBAN", ins.iban);
  addRow("Account number", ins.accountNumber);
  addRow("Mobile number", ins.mobileNumber);
  addRow("Beneficiary name", ins.beneficiaryName);
  if (ins.amountText) addRow("Amount", ins.amountText + " " + (ins.currency || ""));
  addRow("Numeric reference", ins.numericReference);
  addRow("Reference", ins.reference);
  addRow("Payment concept", ins.concept);
  addRow("Merchant tag", ins.merchantTag);
  addRow("Alias", ins.alias);
  addRow("National ID / Iqama", ins.nationalId);
  addRow("Email", ins.email);
  addRow("Company unified number", ins.unifiedNumber);
  addRow("Purpose / note", ins.purpose);
  box.appendChild(el("div", { class: "ledger" }, rows));
  box.appendChild(el("p", { class: "muted small", text: r.feeReality || "" }));
  if (r.nameCheckNote) box.appendChild(el("p", { class: "muted small", text: r.nameCheckNote }));
  if (r.trackingKeyNote) box.appendChild(el("p", { class: "muted small", text: r.trackingKeyNote }));
  if (r.limitNote) box.appendChild(el("p", { class: "muted small", text: r.limitNote }));
  if (r.addressNote) box.appendChild(el("p", { class: "muted small", text: r.addressNote }));
  box.appendChild(el("div", { class: "btn-row" }, [statusBadge(r.state || "awaiting")]));
}
function railClaimConfirm(kind, invoiceInput, refInput, box) {
  const show = (r) => {
    clear(box);
    box.appendChild(el("div", { class: "btn-row" }, [
      statusBadge(r.state),
      el("span", { class: "muted small", text: r.confirmationSource || "" }),
    ]));
  };
  const claimBtn = el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Record payer claim",
    onclick: async () => {
      clear(box);
      try {
        show(await post("/api/fiat/" + kind + "/payments/" + encodeURIComponent(invoiceInput.value.trim()) + "/claim", { payerReference: refInput.value.trim() }));
      } catch (e) { box.appendChild(errorNote(e)); }
    } });
  const confirmBtn = el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Confirm from my bank app",
    onclick: async () => {
      clear(box);
      try {
        show(await post("/api/fiat/" + kind + "/payments/" + encodeURIComponent(invoiceInput.value.trim()) + "/confirm", {}));
      } catch (e) { box.appendChild(errorNote(e)); }
    } });
  return el("div", { class: "btn-row" }, [claimBtn, confirmBtn]);
}
function europeClaimConfirm(railSelect, invoiceInput, refInput, box) {
  const show = (r) => {
    clear(box);
    box.appendChild(el("div", { class: "btn-row" }, [
      statusBadge(r.state),
      el("span", { class: "muted small", text: r.confirmationSource || "" }),
    ]));
  };
  const call = async (action, body) => {
    clear(box);
    try {
      show(await post("/api/fiat/europe/" + railSelect.value + "/payments/" + encodeURIComponent(invoiceInput.value.trim()) + "/" + action, body));
    } catch (e) { box.appendChild(errorNote(e)); }
  };
  const claimBtn = el("button", { class: "btn btn-ghost btn-sm", type: "button", text: "Record payer claim",
    onclick: () => call("claim", { payerReference: refInput.value.trim() }) });
  const confirmBtn = el("button", { class: "btn btn-primary btn-sm", type: "button", text: "Confirm from my bank app",
    onclick: () => call("confirm", {}) });
  return el("div", { class: "btn-row" }, [claimBtn, confirmBtn]);
}
async function pageFiatRails(main) {
  let emvcoInfo, khqrInfo, europeInfo, speiInfo, egyptInfo, gulfInfo;
  try {
    emvcoInfo = await api("/api/fiat/emvco/info");
    khqrInfo = await api("/api/fiat/khqr/info");
    europeInfo = await api("/api/fiat/europe/info");
    speiInfo = await api("/api/fiat/spei/info");
    egyptInfo = await api("/api/fiat/egypt/info");
    gulfInfo = await api("/api/fiat/gulf/info");
  } catch (e) { main.appendChild(errorNote(e)); return; }
  const feeRows = (emvcoInfo.rails || []).map((r) => ledgerRow(RAIL_TITLES[r.rail] || r.rail, r.feeReality, null));
  (khqrInfo.rails || []).forEach((r) => feeRows.push(ledgerRow(RAIL_TITLES[r.rail] || r.rail, r.feeReality, null)));
  (europeInfo.rails || []).forEach((r) => feeRows.push(ledgerRow(RAIL_TITLES[r.rail] || r.rail, r.feeReality, null)));
  (speiInfo.rails || []).forEach((r) => feeRows.push(ledgerRow("SPEI (Mexico)", r.feeReality, null)));
  (egyptInfo.rails || []).forEach((r) => feeRows.push(ledgerRow("InstaPay / IPN (Egypt)", r.feeReality, null)));
  (gulfInfo.rails || []).forEach((r) => feeRows.push(ledgerRow(r.displayName + (r.priceStatus === "unpriced" ? " — UNPRICED" : ""), r.feeReality, null)));
  main.appendChild(panel("Rails and their real fees",
    "Every rail here pays your own bank account directly. The fee words are each rail's own, exactly as researched; a rail is only called free when the scheme itself charges nothing. The SweepRoute platform fee (USD 1 plus 1%) is separate and is settled in stablecoin. Nothing on these rails confirms by itself: a payer reference is a claim, and only you confirm, from your own bank app or statement.",
    [el("div", { class: "ledger" }, feeRows)]));
  main.appendChild(el("p", { class: "muted small", text: "UPI and SEPA accounts are managed through their own API endpoints today. This page manages the six EMVCo rails, KHQR and the Europe pack." }));

  /* KHQR: register, build, claim, confirm. */
  const kMsg = el("div", { role: "status" });
  const kAccount = textInput("accountId", { placeholder: "name@bankcode, for example shop@devb", required: "required" });
  const kKind = el("select", { name: "kind" }, [
    el("option", { value: "individual", text: "Individual or solo merchant (tag 29)" }),
    el("option", { value: "corporate", text: "Corporate merchant (tag 30)" }),
  ]);
  const kMerchantId = textInput("merchantId", { placeholder: "Merchant ID from the acquiring bank (corporate only)" });
  const kBank = textInput("acquiringBank", { placeholder: "Acquiring bank name (optional)" });
  const kCurrency = el("select", { name: "currency" }, [
    el("option", { value: "KHR", text: "Cambodian riel (KHR)" }),
    el("option", { value: "USD", text: "US dollar (USD)" }),
  ]);
  const kForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Bakong account ID", kAccount), field("Account kind", kKind),
      field("Merchant ID", kMerchantId), field("Acquiring bank", kBank),
      field("Currency", kCurrency),
    ]),
    el("p", { class: "muted small", text: "The Bakong account ID is issued by a Bakong member bank; this node records the one you already hold and cannot issue one. A new registration starts unverified." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register KHQR account" }),
    kMsg,
  ]);
  kForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(kMsg);
    try {
      const r = await post("/api/fiat/khqr/accounts", {
        accountId: kAccount.value.trim(), kind: kKind.value,
        merchantId: kMerchantId.value.trim() || null,
        acquiringBank: kBank.value.trim() || null, currency: kCurrency.value,
      });
      kMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered " + r.accountId + " (" + r.kind + ", " + r.currency + ")." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { kMsg.appendChild(errorNote(e)); }
  });
  const kInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const kName = textInput("merchantName", { placeholder: "Name the payer sees, up to 25 characters", required: "required" });
  const kCity = textInput("merchantCity", { placeholder: "City, up to 15 characters", required: "required" });
  const kAmount = textInput("amountMinor", { placeholder: "Whole riels (KHR) or cents (USD); empty = static code" });
  const kQrBox = el("div", {});
  const kBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Invoice reference", kInvoice), field("Merchant name", kName),
      field("Merchant city", kCity), field("Amount (smallest unit)", kAmount),
    ]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build KHQR code" }),
    kQrBox,
  ]);
  kBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(kQrBox);
    const body = { invoiceId: kInvoice.value.trim(), merchantName: kName.value.trim(), merchantCity: kCity.value.trim() };
    const raw = kAmount.value.trim();
    if (raw) {
      if (!/^\d+$/.test(raw)) { kQrBox.appendChild(el("p", { class: "err", text: "Amount must be a whole number in the smallest unit." })); return; }
      body.amountMinor = Number(raw);
    }
    try { railQrResult(kQrBox, await post("/api/fiat/khqr/qr", body)); }
    catch (e) { kQrBox.appendChild(errorNote(e)); }
  });
  const kClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const kClaimRef = textInput("payerReference", { placeholder: "Reference the payer gives you" });
  const kClaimBox = el("div", {});
  main.appendChild(panel("KHQR (Cambodia)", khqrInfo.rails && khqrInfo.rails[0] ? khqrInfo.rails[0].feeReality : "", [
    kForm,
    el("h3", { text: "Build a code" }),
    kBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", kClaimInvoice), field("Payer reference", kClaimRef)]),
    railClaimConfirm("khqr", kClaimInvoice, kClaimRef, kClaimBox),
    kClaimBox,
  ]));

  /* EMVCo rails: register, build, claim, confirm. */
  const eMsg = el("div", { role: "status" });
  const eRail = el("select", { name: "rail" },
    (emvcoInfo.rails || []).map((r) => el("option", { value: r.rail, text: RAIL_TITLES[r.rail] || r.rail })));
  const eAccount = textInput("accountId", { placeholder: "Proxy, UEN or acquirer merchant ID", required: "required" });
  const eForm = el("form", {}, [
    el("div", { class: "form-grid" }, [field("Rail", eRail), field("Account or merchant ID", eAccount)]),
    el("p", { class: "muted small", text: "For DuitNow QR, QR Ph and QRIS this records a merchant ID your acquirer already issued; this node cannot issue one, and the acquirer's fee applies whatever code is built." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register rail account" }),
    eMsg,
  ]);
  eForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(eMsg);
    try {
      const r = await post("/api/fiat/emvco/accounts", { rail: eRail.value, accountId: eAccount.value.trim() });
      eMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered " + r.accountId + " on " + (RAIL_TITLES[r.rail] || r.rail) + "." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { eMsg.appendChild(errorNote(e)); }
  });
  const eInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const eName = textInput("merchantName", { placeholder: "Name the payer sees, up to 25 characters", required: "required" });
  const eCity = textInput("merchantCity", { placeholder: "City, up to 15 characters", required: "required" });
  const eAmount = textInput("amountMinor", { placeholder: "Smallest unit; empty = static code" });
  const eBin = textInput("bankBin", { placeholder: "VietQR only: 6-digit bank BIN" });
  const eQrBox = el("div", {});
  const eBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Invoice reference", eInvoice), field("Merchant name", eName),
      field("Merchant city", eCity), field("Amount (smallest unit)", eAmount),
      field("Bank BIN", eBin),
    ]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build rail code" }),
    eQrBox,
  ]);
  eBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(eQrBox);
    const body = { rail: eRail.value, invoiceId: eInvoice.value.trim(), merchantName: eName.value.trim(), merchantCity: eCity.value.trim() };
    const raw = eAmount.value.trim();
    if (raw) {
      if (!/^\d+$/.test(raw)) { eQrBox.appendChild(el("p", { class: "err", text: "Amount must be a whole number in the smallest unit." })); return; }
      body.amountMinor = Number(raw);
    }
    if (eBin.value.trim()) body.bankBin = eBin.value.trim();
    try { railQrResult(eQrBox, await post("/api/fiat/emvco/qr", body)); }
    catch (e) { eQrBox.appendChild(errorNote(e)); }
  });
  const eClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const eClaimRef = textInput("payerReference", { placeholder: "Reference the payer gives you" });
  const eClaimBox = el("div", {});
  main.appendChild(panel("EMVCo rails", "PromptPay, VietQR, PayNow, DuitNow QR, QR Ph and QRIS share one payload builder and one confirmation model.", [
    eForm,
    el("h3", { text: "Build a code" }),
    eBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", eClaimInvoice), field("Payer reference", eClaimRef)]),
    railClaimConfirm("emvco", eClaimInvoice, eClaimRef, eClaimBox),
    eClaimBox,
  ]));

  /* Europe pack: SPAYD, PAY by square, UPN QR, ZBP. Hungary parked. */
  const uMsg = el("div", { role: "status" });
  const uRail = el("select", { name: "rail" },
    (europeInfo.rails || []).map((r) => el("option", { value: r.rail, text: RAIL_TITLES[r.rail] || r.rail })));
  const uIban = textInput("iban", { placeholder: "IBAN (Czechia, Slovakia, Slovenia)" });
  const uBic = textInput("bic", { placeholder: "BIC (optional)" });
  const uName = textInput("recipientName", { placeholder: "Account holder name the bank holds" });
  const uCurrency = textInput("currency", { placeholder: "Currency: CZK or EUR" });
  const uNip = textInput("recipientId", { placeholder: "Poland only: recipient NIP, 10 digits (optional)" });
  const uNrb = textInput("accountNrb", { placeholder: "Poland only: account number NRB, 26 digits" });
  const uStreet = textInput("recipientStreet", { placeholder: "Slovenia only: street and number" });
  const uCity = textInput("recipientCity", { placeholder: "Slovenia only: postcode and city" });
  const uPurpose = textInput("purposeCode", { placeholder: "Slovenia only: purpose code, 4 capitals, e.g. OTHR" });
  const uForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Rail", uRail), field("IBAN", uIban), field("BIC", uBic),
      field("Account holder name", uName), field("Currency", uCurrency),
      field("Recipient NIP (Poland)", uNip), field("Account NRB (Poland)", uNrb),
      field("Street (Slovenia)", uStreet), field("City (Slovenia)", uCity),
      field("Purpose code (Slovenia)", uPurpose),
    ]),
    el("p", { class: "muted small", text: "Fill the fields for the rail you pick; the other fields are ignored. Slovakia needs the account holder name (the beneficiary name is required by the PAY by square specification). A new registration starts unverified." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register Europe account" }),
    uMsg,
  ]);
  uForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(uMsg);
    try {
      const r = await post("/api/fiat/europe/" + uRail.value + "/accounts", {
        iban: uIban.value.trim() || null, bic: uBic.value.trim() || null,
        recipientName: uName.value.trim() || null, beneficiaryName: uName.value.trim() || null,
        currency: uCurrency.value.trim() || null,
        recipientId: uNip.value.trim() || null, accountNrb: uNrb.value.trim() || null,
        recipientStreet: uStreet.value.trim() || null, recipientCity: uCity.value.trim() || null,
        purposeCode: uPurpose.value.trim() || null,
      });
      uMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered " + r.account + " on " + (RAIL_TITLES[r.rail] || r.rail) + "." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { uMsg.appendChild(errorNote(e)); }
  });
  const uInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const uAmount = textInput("amountText", { placeholder: "Amount, for example 450.00; empty lets the payer type it (Slovenia, Poland)" });
  const uReference = textInput("reference", { placeholder: "Invoice reference; for Slovenia the full SI or RF reference; for Poland the payment title", required: "required" });
  const uQrBox = el("div", {});
  const uBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Invoice reference", uInvoice), field("Amount", uAmount), field("Reference", uReference),
    ]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build Europe code" }),
    uQrBox,
  ]);
  uBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(uQrBox);
    const body = { invoiceId: uInvoice.value.trim(), reference: uReference.value.trim() };
    if (uAmount.value.trim()) body.amountText = uAmount.value.trim();
    try { railQrResult(uQrBox, await post("/api/fiat/europe/" + uRail.value + "/qr", body)); }
    catch (e) { uQrBox.appendChild(errorNote(e)); }
  });
  const uClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const uClaimRef = textInput("payerReference", { placeholder: "Reference the payer gives you" });
  const uClaimBox = el("div", {});
  const parkedNote = (europeInfo.parked && europeInfo.parked[0])
    ? "Hungary is not built: " + europeInfo.parked[0].reason + "."
    : "";
  main.appendChild(panel("Europe pack", "Czechia (SPAYD), Slovakia (PAY by square), Slovenia (UPN QR) and Poland (ZBP) transfer codes, each built from its own national standard. " + parkedNote, [
    uForm,
    el("h3", { text: "Build a code" }),
    uBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", uClaimInvoice), field("Payer reference", uClaimRef)]),
    europeClaimConfirm(uRail, uClaimInvoice, uClaimRef, uClaimBox),
    uClaimBox,
  ]));

  /* SPEI (Mexico): details plus reference, no QR. CoDi is parked. */
  const sMsg = el("div", { role: "status" });
  const sClabe = textInput("clabe", { placeholder: "18-digit CLABE", required: "required" });
  const sName = textInput("beneficiaryName", { placeholder: "Name the bank holds for the account", required: "required" });
  const sForm = el("form", {}, [
    el("div", { class: "form-grid" }, [field("CLABE", sClabe), field("Beneficiary name", sName)]),
    el("p", { class: "muted small", text: "The CLABE check digit is verified before the account is recorded. A new registration starts unverified." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register SPEI account" }),
    sMsg,
  ]);
  sForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(sMsg);
    try {
      const r = await post("/api/fiat/spei/accounts", { clabe: sClabe.value.trim(), beneficiaryName: sName.value.trim() });
      sMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered CLABE " + r.clabe + " for " + r.beneficiaryName + "." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { sMsg.appendChild(errorNote(e)); }
  });
  const sInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const sAmount = textInput("amountText", { placeholder: "Amount in pesos, for example 1250.50", required: "required" });
  const sBox = el("div", {});
  const sBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [field("Invoice reference", sInvoice), field("Amount (MXN)", sAmount)]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build SPEI instruction" }),
    sBox,
  ]);
  sBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(sBox);
    try {
      railDetailsResult(sBox, await post("/api/fiat/spei/instructions", { invoiceId: sInvoice.value.trim(), amountText: sAmount.value.trim() }));
    } catch (e) { sBox.appendChild(errorNote(e)); }
  });
  const sClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const sClaimRef = textInput("payerReference", { placeholder: "Reference or tracking key the payer gives you" });
  const sClaimBox = el("div", {});
  const codiNote = (speiInfo.parked && speiInfo.parked[0])
    ? "CoDi QR is not built: " + speiInfo.parked[0].reason + "."
    : "";
  main.appendChild(panel("SPEI (Mexico)", (speiInfo.rails && speiInfo.rails[0] ? speiInfo.rails[0].feeReality : "") + " " + codiNote, [
    sForm,
    el("h3", { text: "Build an instruction" }),
    sBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", sClaimInvoice), field("Payer reference", sClaimRef)]),
    railClaimConfirm("spei", sClaimInvoice, sClaimRef, sClaimBox),
    sClaimBox,
  ]));

  /* Egypt IPN: details plus reference, no QR exists for merchants. */
  const gMsg = el("div", { role: "status" });
  const gForm2 = el("select", { name: "addressForm" }, [
    el("option", { value: "ipa", text: "Instant Payment Address (name@instapay)" }),
    el("option", { value: "mobile", text: "Mobile number" }),
    el("option", { value: "account", text: "Bank account number" }),
    el("option", { value: "iban", text: "Egyptian IBAN" }),
  ]);
  const gAddress = textInput("addressValue", { placeholder: "The address exactly as your bank shows it", required: "required" });
  const gName = textInput("beneficiaryName", { placeholder: "Name the bank holds for the account", required: "required" });
  const gForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Address form", gForm2), field("Address", gAddress), field("Beneficiary name", gName),
    ]),
    el("p", { class: "muted small", text: "An IPA is stored exactly as you enter it; no format rule is invented for it. A new registration starts unverified." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register Egypt account" }),
    gMsg,
  ]);
  gForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(gMsg);
    try {
      const r = await post("/api/fiat/egypt/accounts", {
        addressForm: gForm2.value, addressValue: gAddress.value.trim(), beneficiaryName: gName.value.trim(),
      });
      gMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered " + r.address + " for " + r.beneficiaryName + "." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { gMsg.appendChild(errorNote(e)); }
  });
  const gInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const gAmount = textInput("amountText", { placeholder: "Amount in Egyptian pounds, for example 250.00", required: "required" });
  const gBox = el("div", {});
  const gBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [field("Invoice reference", gInvoice), field("Amount (EGP)", gAmount)]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build Egypt instruction" }),
    gBox,
  ]);
  gBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(gBox);
    try {
      railDetailsResult(gBox, await post("/api/fiat/egypt/instructions", { invoiceId: gInvoice.value.trim(), amountText: gAmount.value.trim() }));
    } catch (e) { gBox.appendChild(errorNote(e)); }
  });
  const gClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const gClaimRef = textInput("payerReference", { placeholder: "Reference the payer gives you" });
  const gClaimBox = el("div", {});
  main.appendChild(panel("InstaPay / IPN (Egypt)", (egyptInfo.rails && egyptInfo.rails[0] ? egyptInfo.rails[0].feeReality : "") + " There is no InstaPay merchant QR; this rail is details plus reference only.", [
    gForm,
    el("h3", { text: "Build an instruction" }),
    gBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", gClaimInvoice), field("Payer reference", gClaimRef)]),
    railClaimConfirm("egypt", gClaimInvoice, gClaimRef, gClaimBox),
    gClaimBox,
  ]));

  /* Gulf alias pack: alias plus reference for Aani, Fawran, WAMD and
   * sarie. No QR is generated for any of them: no public generation
   * specification exists. A rail serves instructions for an account
   * only after that account's bank merchant terms are on file. */
  const GULF_FORMS = {
    aani: [["tag", "Merchant tag (issued by your bank or PSP)"], ["mobile", "Mobile number"], ["email", "Email address"], ["iban", "UAE IBAN"]],
    fawran: [["mobile", "Mobile number"], ["alias", "Fawran alias"], ["iban", "Qatari IBAN"]],
    wamd: [["mobile", "Kuwaiti mobile number"]],
    sarie: [["mobile", "Mobile number"], ["national_id", "National ID / Iqama"], ["email", "Email address"], ["unified_number", "Company unified number"], ["iban", "Saudi IBAN"]],
  };
  const wRail = el("select", { name: "rail" }, [
    el("option", { value: "aani", text: "Aani (UAE)" }),
    el("option", { value: "fawran", text: "Fawran (Qatar)" }),
    el("option", { value: "wamd", text: "WAMD (Kuwait)" }),
    el("option", { value: "sarie", text: "sarie (Saudi Arabia)" }),
  ]);
  const wFormSel = el("select", { name: "addressForm" }, []);
  const fillGulfForms = () => {
    clear(wFormSel);
    (GULF_FORMS[wRail.value] || []).forEach(([value, label]) => wFormSel.appendChild(el("option", { value, text: label })));
  };
  wRail.addEventListener("change", fillGulfForms);
  fillGulfForms();
  const wMsg = el("div", { role: "status" });
  const wAddress = textInput("addressValue", { placeholder: "The address exactly as your bank shows it", required: "required" });
  const wName = textInput("beneficiaryName", { placeholder: "Name the bank holds for the account", required: "required" });
  const wTermsNote = el("p", { class: "muted small", text: "A new registration starts unverified, with the bank merchant terms NOT on file: the rail stays off for the account until the terms are recorded." });
  const wTermsBtn = el("button", { class: "btn btn-ghost", type: "button", text: "Record bank terms on file for this rail" });
  wTermsBtn.addEventListener("click", async () => {
    clear(wMsg);
    try {
      const r = await post("/api/fiat/gulf/accounts/bank-terms", { rail: wRail.value });
      wMsg.appendChild(el("p", { text: "Bank merchant terms on file for " + r.displayName + ": the rail is on for this account." }));
    } catch (e) { wMsg.appendChild(errorNote(e)); }
  });
  const wForm = el("form", {}, [
    el("div", { class: "form-grid" }, [
      field("Rail", wRail), field("Address form", wFormSel), field("Address", wAddress), field("Beneficiary name", wName),
    ]),
    el("p", { class: "muted small", text: "Addresses are stored exactly as you enter them; alias rules belong to each bank and none is invented here. WAMD pays a mobile number only." }),
    el("button", { class: "btn btn-primary", type: "submit", text: "Register Gulf account" }),
    wTermsNote,
    el("div", { class: "btn-row" }, [wTermsBtn]),
    wMsg,
  ]);
  wForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(wMsg);
    try {
      const r = await post("/api/fiat/gulf/accounts", {
        rail: wRail.value, addressForm: wFormSel.value, addressValue: wAddress.value.trim(), beneficiaryName: wName.value.trim(),
      });
      wMsg.appendChild(el("div", { class: "btn-row" }, [
        el("span", { text: "Registered " + r.address + " on " + r.displayName + " for " + r.beneficiaryName + ". Bank terms on file: " + (r.bankTermsOnFile ? "yes" : "no") + "." }),
        statusBadge(r.verification),
      ]));
    } catch (e) { wMsg.appendChild(errorNote(e)); }
  });
  const wInvoice = textInput("invoiceId", { placeholder: "Invoice reference, for example inv-1001", required: "required" });
  const wAmount = textInput("amountText", { placeholder: "Amount in the rail's currency, for example 120.00", required: "required" });
  const wPurpose = textInput("purpose", { placeholder: "Purpose / note for the payer (optional; WAMD asks for one)" });
  const wBox = el("div", {});
  const wBuildForm = el("form", {}, [
    el("div", { class: "form-grid" }, [field("Invoice reference", wInvoice), field("Amount", wAmount), field("Purpose / note", wPurpose)]),
    el("button", { class: "btn btn-primary", type: "submit", text: "Build Gulf instruction" }),
    wBox,
  ]);
  wBuildForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    clear(wBox);
    try {
      railDetailsResult(wBox, await post("/api/fiat/gulf/instructions", { rail: wRail.value, invoiceId: wInvoice.value.trim(), amountText: wAmount.value.trim(), purpose: wPurpose.value.trim() || undefined }));
    } catch (e) { wBox.appendChild(errorNote(e)); }
  });
  const wClaimInvoice = textInput("claimInvoice", { placeholder: "Invoice reference" });
  const wClaimRef = textInput("payerReference", { placeholder: "Reference the payer gives you" });
  const wClaimBox = el("div", {});
  main.appendChild(panel("Gulf alias rails (Aani, Fawran, WAMD, sarie)", "Alias plus reference only: no QR is generated for any Gulf rail, because no public generation specification exists. Aani is UNPRICED: the platform is fee-free, and your own bank or payment service provider sets your price; there is no published Aani tariff.", [
    wForm,
    el("h3", { text: "Build an instruction" }),
    wBuildForm,
    el("h3", { text: "Claims and confirmation" }),
    el("div", { class: "form-grid" }, [field("Invoice reference", wClaimInvoice), field("Payer reference", wClaimRef)]),
    railClaimConfirm("gulf", wClaimInvoice, wClaimRef, wClaimBox),
    wClaimBox,
  ]));
}

/* ---------- Menu and routing ---------- */
const NAV = [
  ["Overview", [["overview", "Overview"], ["health", "Health"], ["alerts", "Alerts"], ["backup", "Backup"], ["cloud", "Cloud link"]]],
  ["Merchants", [["merchants", "All merchants"], ["add-merchant", "Add merchant"], ["merchant-view", "Merchant view (planned)"]]],
  ["Projects", [["projects", "All projects"], ["create-project", "Create project"], ["sweep-settings", "Sweep settings"]]],
  ["Money", [["invoices", "Invoices"], ["create-invoice", "Create invoice"], ["transactions", "Transactions"], ["sweeps", "Sweeps"], ["escrow", "Escrow"], ["watcher", "Watcher"], ["wallet-balance", "Wallet balance"], ["conversions", "Conversions"], ["whop", "Whop card payments"]]],
  ["Fiat rails", [["fiat-rails", "Fiat rails"]]],
  ["Connect", [["api-keys", "API keys"], ["webhooks", "Webhooks"], ["deliveries", "Deliveries"]]],
  ["Admin", [["users", "Users"], ["security", "Security"], ["settings", "Settings"]]],
];
const PAGES = {
  "overview": ["Overview", "Merchants, projects, invoices, sweeps and commission. This node does not hold customer money.", pageOverview],
  "health": ["Health", "Is this node well?", pageHealth],
  "alerts": ["Alerts", "Problems that need you.", pageAlerts],
  "backup": ["Backup", "Can this node be restored?", pageBackup],
  "cloud": ["Cloud link", "Operator control only. No money, no merchant data.", pageCloud],
  "merchants": ["Merchants", "Add, check and safely remove merchants.", pageMerchants],
  "add-merchant": ["Add merchant", "Their wallet, their money. You take your markup on each payment.", pageAddMerchant],
  "merchant-view": ["Merchant view", "Planned. Isolation is not proven yet.", pageMerchantView],
  "projects": ["Projects", "One project per merchant store.", pageProjects],
  "create-project": ["Create project", "Wallet, webhook, fee payer and your markup.", pageCreateProject],
  "sweep-settings": ["Sweep settings", "When paid deposits move on.", pageSweepSettings],
  "invoices": ["Invoices", "Deposit address and QR code for each order.", pageInvoices],
  "create-invoice": ["Create invoice", "Exact amount, fresh address, clear split.", pageCreateInvoice],
  "transactions": ["Transactions", "Every payment and its three-way split.", pageTransactions],
  "sweeps": ["Sweeps", "Paid deposits sent to merchant, operator and platform.", pageSweeps],
  "escrow": ["Escrow", "Blocked payouts stay claimable by the old wallet.", pageEscrow],
  "watcher": ["Watcher", "Payments seen and confirmed on each network.", pageWatcher],
  "wallet-balance": ["Wallet balance", "Your contract wallet balances and one-click conversion to your bank.", pageWalletBalance],
  "fiat-rails": ["Fiat rails", "Bank rails that pay your own bank account directly.", pageFiatRails],
  "conversions": ["Conversions", "One-click conversions to your bank account, stage by stage.", pageConversions],
  "whop": ["Whop card payments", "Customers pay by card through your own Whop account. Whop settles to your bank.", pageWhop],
  "api-keys": ["API keys", "Shown once, stored as a fingerprint only.", pageApiKeys],
  "webhooks": ["Webhooks", "Paid messages to the merchant system.", pageWebhooks],
  "deliveries": ["Deliveries", "Did the merchant system get the message?", pageDeliveries],
  "users": ["Users", "Who can sign in, and with what role.", pageUsers],
  "security": ["Security", "Password and two-factor sign in.", pageSecurity],
  "settings": ["Settings", "This node, its fee and its theme.", pageSettings],
};

function buildNav(container) {
  clear(container);
  NAV.forEach(([group, items]) => {
    container.appendChild(el("p", { class: "rail-group", text: group }));
    items.forEach(([page, label]) => {
      container.appendChild(el("button", {
        class: "rail-link" + (state.page === page ? " active" : ""),
        type: "button", text: label, "data-nav": page,
        onclick: () => { $("menu-sheet").classList.add("hidden"); go(page); },
      }));
    });
  });
}
function markNav() {
  document.querySelectorAll("[data-nav]").forEach((b) => {
    b.classList.toggle("active", b.getAttribute("data-nav") === state.page);
  });
  document.querySelectorAll("#bottom-nav [data-page]").forEach((b) => {
    b.classList.toggle("active", b.getAttribute("data-page") === state.page);
  });
}

async function go(page) {
  if (!PAGES[page]) page = "overview";
  state.page = page;
  if (location.hash !== "#" + page) history.replaceState(null, "", "#" + page);
  const [title, sub, render] = PAGES[page];
  const main = $("main");
  clear(main);
  main.appendChild(el("div", { class: "page-head" }, [
    el("h1", { text: title }),
    el("p", { class: "muted", text: sub }),
  ]));
  markNav();
  try { await render(main); }
  catch (err) {
    if (err.status === 401) { showAuth(); return; }
    main.appendChild(errorNote(err));
  }
  refreshHealth();
}

function showOnly(id) {
  ["view-setup", "view-login", "view-checkout", "view-dashboard"].forEach((v) => {
    $(v).classList.toggle("hidden", v !== id);
  });
  const signedIn = id === "view-dashboard";
  document.body.classList.toggle("in-app", signedIn);
  $("logout-btn").classList.toggle("hidden", !signedIn);
  $("bottom-nav").classList.toggle("hidden", !signedIn);
  if (!signedIn) $("menu-sheet").classList.add("hidden");
}
async function showAuth() {
  stopCheckoutTimers();
  try {
    const s = await api("/api/auth/setup-status");
    showOnly(s.initialized ? "view-login" : "view-setup");
  } catch (e) { showOnly("view-login"); }
  refreshHealth();
}
async function doLogout(callApi) {
  if (callApi !== false) { try { await post("/api/auth/logout"); } catch (e) { /* already out */ } }
  state.user = null;
  showOnly("view-login");
  refreshHealth();
}
async function enterDashboard(user) {
  if (user) state.user = user;
  const u = state.user;
  $("rail-user").textContent = u && u.email
    ? u.email + " · " + (ROLE_LABEL[u.role] || u.role || "signed in")
    : "Signed in";
  showOnly("view-dashboard");
  buildNav($("rail-nav"));
  buildNav($("sheet-nav"));
  const page = location.hash.replace("#", "");
  await go(PAGES[page] ? page : "overview");
}

/* ---------- Checkout page ---------- */
let checkoutPollTimer = null;
let checkoutCountdownTimer = null;
let checkoutQrMode = "uri";
function stopCheckoutTimers() {
  if (checkoutPollTimer) { clearInterval(checkoutPollTimer); checkoutPollTimer = null; }
  if (checkoutCountdownTimer) { clearInterval(checkoutCountdownTimer); checkoutCountdownTimer = null; }
}
function isPaymentPayable(payment) {
  const st = String(payment.status || "").toLowerCase();
  if (!["pending", "scanning", "confirming", "detected"].includes(st)) return false;
  if (typeof payment.remainingAmount !== "string" || !/^\d+$/.test(payment.remainingAmount)) return false;
  if (BigInt(payment.remainingAmount) <= 0n) return false;
  if (!/^0x[0-9a-fA-F]{40}$/.test(String(payment.tokenAddress || "")) ||
      !/^0x[0-9a-fA-F]{40}$/.test(String(payment.depositAddress || ""))) return false;
  if (!Number.isSafeInteger(Number(payment.chainId)) || Number(payment.chainId) <= 0) return false;
  const allowed = ALLOWLISTED_CHAIN_TOKENS[Number(payment.chainId)];
  if (allowed && String(payment.tokenAddress).toLowerCase() !== allowed) return false;
  if (!payment.expiresAt) return false;
  const expMs = Date.parse(payment.expiresAt);
  return !Number.isNaN(expMs) && expMs > Date.now();
}
function encodeErc20Transfer(toAddr, amountStr) {
  if (!/^0x[0-9a-fA-F]{40}$/.test(String(toAddr || "")) ||
      typeof amountStr !== "string" || !/^\d+$/.test(amountStr)) {
    throw new Error("payment amount or token address is unavailable");
  }
  const cleanTo = String(toAddr).replace(/^0x/i, "").toLowerCase().padStart(64, "0");
  return "0xa9059cbb" + cleanTo + BigInt(amountStr).toString(16).padStart(64, "0");
}
function renderCheckoutQr(payment) {
  const img = $("co-qr");
  const addrBtn = $("co-qr-mode-addr");
  const uriBtn = $("co-qr-mode-uri");
  const warn = $("co-qr-warning");
  const payable = isPaymentPayable(payment);
  addrBtn.className = "btn btn-sm " + (checkoutQrMode === "address" ? "btn-primary" : "btn-ghost");
  uriBtn.className = "btn btn-sm " + (checkoutQrMode === "uri" ? "btn-primary" : "btn-ghost");
  addrBtn.disabled = !payable;
  uriBtn.disabled = !payable;
  if (!payable) {
    img.removeAttribute("src");
    img.classList.add("hidden");
    warn.textContent = "This invoice is closed, expired, or already paid. Do not send more money.";
    return;
  }
  img.classList.remove("hidden");
  img.src = "/api/checkout/" + encodeURIComponent(payment.id) + "/qr.svg?mode=" + encodeURIComponent(checkoutQrMode);
  warn.textContent = checkoutQrMode === "address"
    ? "Warning: the address-only code does not carry the coin, network or amount. Check all three in your wallet."
    : "This code carries the exact coin, network and amount still to pay.";
}
async function payWithBrowserWallet(payment) {
  const msg = $("co-msg");
  if (!isPaymentPayable(payment)) { msg.textContent = "This invoice is closed or has nothing left to pay."; return; }
  if (!window.ethereum || typeof window.ethereum.request !== "function") {
    msg.textContent = "No browser wallet found. Scan the QR code or copy the address to pay from your wallet app.";
    return;
  }
  const chainIdNum = Number(payment.chainId);
  const chainHex = "0x" + chainIdNum.toString(16);
  const meta = CHAIN_META[chainIdNum];
  try {
    const accounts = await window.ethereum.request({ method: "eth_requestAccounts" });
    const from = accounts && accounts[0];
    if (!from) throw new Error("No wallet account selected");
    try {
      await window.ethereum.request({ method: "wallet_switchEthereumChain", params: [{ chainId: chainHex }] });
    } catch (swErr) {
      if (swErr && swErr.code === 4902 && meta) {
        await window.ethereum.request({ method: "wallet_addEthereumChain", params: [{
          chainId: chainHex, chainName: meta.name, rpcUrls: [meta.rpc],
          nativeCurrency: meta.currency,
          blockExplorerUrls: [meta.explorer.replace(/tx\/$/, "")],
        }] });
      } else throw swErr;
    }
    const latestPayment = (await api("/api/checkout/" + encodeURIComponent(payment.id))).payment;
    if (!isPaymentPayable(latestPayment)) { msg.textContent = "This invoice changed and is no longer payable. Do not send funds."; return; }
    if (Number(latestPayment.chainId) !== chainIdNum ||
        latestPayment.status !== payment.status ||
        latestPayment.remainingAmount !== payment.remainingAmount ||
        latestPayment.receivedAmount !== payment.receivedAmount ||
        latestPayment.expiresAt !== payment.expiresAt) {
      msg.textContent = "This invoice just changed. Check the refreshed amount before paying.";
      await loadCheckout(payment.id);
      return;
    }
    const data = encodeErc20Transfer(latestPayment.depositAddress, latestPayment.remainingAmount);
    const txHash = await window.ethereum.request({
      method: "eth_sendTransaction",
      params: [{ from, to: latestPayment.tokenAddress, data, value: "0x0" }],
    });
    clear(msg);
    msg.appendChild(document.createTextNode("Sent. Transaction: "));
    if (meta && /^0x[0-9a-fA-F]{64}$/.test(String(txHash))) {
      msg.appendChild(el("a", { href: meta.explorer + txHash, target: "_blank", rel: "noopener noreferrer", text: txHash }));
    } else msg.appendChild(el("span", { class: "wrap", text: String(txHash) }));
  } catch (err) {
    msg.textContent = "Wallet payment was cancelled or failed: " + (err && err.message ? err.message : err);
  }
}
async function loadCheckout(id) {
  stopCheckoutTimers();
  showOnly("view-checkout");
  const walletBtn = $("co-wallet-pay");
  const copyBtn = $("co-copy");
  const addrBtn = $("co-qr-mode-addr");
  const uriBtn = $("co-qr-mode-uri");
  // One place closes checkout: wallet, copy, address-only and payment-code
  // buttons all switch off and lose their click handlers, and the QR hides.
  // Cancelled, expired, paid, unloadable and expiry-unknown invoices all
  // end here, so nothing payable stays on screen by accident.
  const disableClosedCheckout = (reason) => {
    walletBtn.disabled = true;
    walletBtn.textContent = "Payment closed";
    walletBtn.onclick = null;
    copyBtn.disabled = true;
    copyBtn.onclick = null;
    addrBtn.disabled = true;
    addrBtn.onclick = null;
    uriBtn.disabled = true;
    uriBtn.onclick = null;
    const img = $("co-qr");
    img.removeAttribute("src");
    img.classList.add("hidden");
    $("co-qr-warning").textContent = reason;
  };
  let payment;
  try {
    payment = (await api("/api/checkout/" + encodeURIComponent(id))).payment;
  } catch (err) {
    disableClosedCheckout("This invoice could not be loaded. Do not send funds.");
    $("co-msg").textContent = "Could not load this invoice: " + err.message;
    return;
  }
  const st = String(payment.status || "").toLowerCase();
  const coStatus = $("co-status");
  coStatus.textContent = {
    pending: "Waiting for payment", scanning: "Watching", detected: "Payment seen",
    confirming: "Confirming", complete: "Paid", confirmed: "Paid", swept: "Paid",
    expired: "Expired", cancelled: "Cancelled",
  }[st] || "Checking";
  coStatus.className = ["complete", "confirmed", "swept"].includes(st) ? "badge badge-ok"
    : ["expired", "cancelled", "failed"].includes(st) ? "badge badge-err" : "badge badge-pending";
  $("step-1").classList.toggle("active", st === "pending" || st === "scanning");
  $("step-2").classList.toggle("active", st === "detected" || st === "confirming");
  $("step-3").classList.toggle("active", st === "confirmed" || st === "complete" || st === "swept");
  // No guessed coin or decimals: if the API does not name them, the amount
  // is Unavailable, never a made-up USDC figure.
  const dec = payment.tokenDecimals;
  const sym = typeof payment.tokenSymbol === "string" && payment.tokenSymbol
    ? payment.tokenSymbol : "Unavailable";
  const decimalsAvailable = formatTokenUnits("0", dec) !== "Unavailable";
  $("co-order").textContent = payment.orderId || "Unavailable";
  $("co-chain").textContent = chainName(payment.chainId);
  const remaining = formatTokenUnits(payment.remainingAmount, dec);
  $("co-amount").textContent = remaining === "Unavailable" || sym === "Unavailable"
    ? "Unavailable" : remaining + " " + sym;
  $("co-raw").textContent = decimalsAvailable &&
      typeof payment.remainingAmount === "string" && /^\d+$/.test(payment.remainingAmount) &&
      typeof payment.expectedAmount === "string" && /^\d+$/.test(payment.expectedAmount)
    ? payment.remainingAmount + " of " + payment.expectedAmount + " smallest units"
    : "Unavailable";
  const received = formatTokenUnits(payment.receivedAmount, dec);
  $("co-received").textContent = received === "Unavailable" || sym === "Unavailable"
    ? "Unavailable" : received + " " + sym;
  $("co-confs").textContent = Number.isSafeInteger(payment.confirmations) ? String(payment.confirmations) : "Unavailable";
  $("co-feemode").textContent = payment.feePayerMode === "customer_pays" ? "Customer pays the fee"
    : payment.feePayerMode === "merchant_absorbs" ? "Merchant absorbs the fee" : "Unavailable";
  $("co-address").textContent = payment.depositAddress || "Unavailable";
  const splitBox = $("co-split");
  clear(splitBox);
  splitBox.appendChild(el("h3", { text: "How this payment splits" }));
  splitBox.appendChild(splitRail(payment));
  renderCheckoutQr(payment);
  if (!isPaymentPayable(payment)) {
    disableClosedCheckout(st === "cancelled"
      ? "This invoice was cancelled. Do not send funds."
      : st === "expired"
        ? "Invoice expired. Do not send funds."
        : "This invoice is closed, expired, or already paid. Do not send more money.");
  } else {
    walletBtn.disabled = false;
    walletBtn.textContent = "Pay with browser wallet";
    copyBtn.disabled = false;
    addrBtn.onclick = () => { checkoutQrMode = "address"; renderCheckoutQr(payment); };
    uriBtn.onclick = () => { checkoutQrMode = "uri"; renderCheckoutQr(payment); };
    walletBtn.onclick = () => payWithBrowserWallet(payment);
    copyBtn.onclick = async () => {
      if (!isPaymentPayable(payment)) { disableClosedCheckout("Invoice expired. Do not send funds."); return; }
      await navigator.clipboard.writeText(payment.depositAddress || "");
      $("co-msg").textContent = "Deposit address copied.";
    };
  }
  const cd = $("co-countdown");
  const tick = () => {
    if (!payment.expiresAt || Number.isNaN(Date.parse(payment.expiresAt))) {
      cd.textContent = "Unavailable";
      disableClosedCheckout("Invoice expiry is unavailable. Do not send funds.");
      return;
    }
    const rem = Math.floor((Date.parse(payment.expiresAt) - Date.now()) / 1000);
    if (rem <= 0) {
      cd.textContent = "Expired";
      if (!["complete", "confirmed", "swept"].includes(st)) {
        coStatus.textContent = "Expired";
        coStatus.className = "badge badge-err";
      }
      disableClosedCheckout("Invoice expired. Do not send funds.");
      stopCheckoutTimers();
      return;
    }
    cd.textContent = String(Math.floor(rem / 60)).padStart(2, "0") + ":" + String(rem % 60).padStart(2, "0");
  };
  tick();
  if (isPaymentPayable(payment)) checkoutCountdownTimer = setInterval(tick, 1000);
  // Poll only while the invoice can still change by being paid. Cancelled,
  // expired and paid invoices stop here instead of refreshing forever.
  if (["pending", "scanning", "confirming", "detected"].includes(st)) {
    checkoutPollTimer = setInterval(() => {
      if (location.hash === "#checkout/" + id) loadCheckout(id).catch(() => {});
      else stopCheckoutTimers();
    }, 5000);
  }
}

/* ---------- Boot and auth forms ---------- */
async function boot() {
  initTheme();
  refreshHealth();
  if (location.hash.startsWith("#checkout/")) {
    return loadCheckout(location.hash.replace("#checkout/", ""));
  }
  // Signed-in state comes from the session cookie, never stored in the
  // browser: setup-status returns the user when the session is valid,
  // and a presented refresh cookie is exchanged once when it is not.
  try {
    const s = await api("/api/auth/setup-status");
    if (s.user) return enterDashboard(s.user);
    if (s.canRefresh) {
      const res = await post("/api/auth/refresh");
      return enterDashboard(res.user || null);
    }
    state.user = null;
    showOnly(s.initialized ? "view-login" : "view-setup");
    refreshHealth();
  } catch (e) {
    state.user = null;
    return showAuth();
  }
}
$("setup-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  if (!fd.operatorCollector) delete fd.operatorCollector;
  try {
    await post("/api/auth/setup", fd);
    await enterDashboard({ email: fd.email, role: "root", totpEnabled: false });
  } catch (err) { $("setup-err").textContent = err.message; }
});
$("login-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const fd = Object.fromEntries(new FormData(e.target).entries());
  if (!fd.totpCode) delete fd.totpCode;
  try {
    const res = await post("/api/auth/login", fd);
    await enterDashboard(res.user || { email: fd.email });
  } catch (err) {
    $("login-err").textContent = err.status === 401
      ? "Email, password or two-factor code is wrong. Check them and try again."
      : err.message;
  }
});
$("logout-btn").addEventListener("click", () => doLogout(true));
document.querySelectorAll("[data-logout]").forEach((b) => b.addEventListener("click", () => doLogout(true)));
document.querySelectorAll("#bottom-nav [data-page]").forEach((b) => {
  b.addEventListener("click", () => go(b.getAttribute("data-page")));
});
$("menu-open").addEventListener("click", () => $("menu-sheet").classList.remove("hidden"));
$("menu-close").addEventListener("click", () => $("menu-sheet").classList.add("hidden"));
window.addEventListener("hashchange", () => {
  if (location.hash.startsWith("#checkout/")) {
    loadCheckout(location.hash.replace("#checkout/", ""));
    return;
  }
  stopCheckoutTimers();
  const page = location.hash.replace("#", "");
  if (PAGES[page] && !$("view-dashboard").classList.contains("hidden")) go(page);
  else if (page === "" || page === "/") boot();
});
boot();
