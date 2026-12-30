#!/usr/bin/env python3
"""End-to-end hardened container smoke test suite for sweeproute-node (local & CI).

Each probe function corresponds directly to clauses in CONTRACTS.md.
"""
import base64
import hashlib
import hmac
import json
from pathlib import Path
import re
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid

IMAGE = "sweeproute-node:test"
CONTAINER = "sr-ci-smoke"
FAIL_CONTAINER = "sr-ci-failclosed"
BASE = "http://127.0.0.1:18080"
SETUP_TOKEN = "ci-setup-token-9f8e7d6c5b4a"
ROOT_PW = "SuperStrongPassword123!"
VIEWER_PW = "ViewerStrongPassword123!"


def run(cmd, check=True):
    return subprocess.run(cmd, shell=True, text=True, capture_output=True, check=check)


def req(method, path, body=None, headers=None):
    hdrs = {"Content-Type": "application/json"}
    if headers:
        hdrs.update(headers)
    data = json.dumps(body).encode() if body is not None else None
    r = urllib.request.Request(BASE + path, data=data, headers=hdrs, method=method)
    def headers_dict(msg):
        # Keep every Set-Cookie (session + refresh); a plain dict would drop one.
        out = {}
        for k, v in msg.items():
            if k.lower() == "set-cookie" and any(x.lower() == "set-cookie" for x in out):
                key = next(x for x in out if x.lower() == "set-cookie")
                out[key] = out[key] + "\n" + v
            else:
                out[k] = v
        return out
    try:
        with urllib.request.urlopen(r, timeout=5) as resp:
            raw = resp.read().decode()
            return resp.status, headers_dict(resp.headers), (json.loads(raw) if raw.startswith("{") else raw)
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        return e.code, headers_dict(e.headers), (json.loads(raw) if raw.startswith("{") else raw)


def psql(sql):
    res = subprocess.run(
        ["docker", "exec", "-i", CONTAINER, "su", "-", "postgres", "-c", "psql -v ON_ERROR_STOP=1 -At -d sweeproute"],
        input=sql,
        text=True,
        capture_output=True,
    )
    return res


def totp(b32_secret, step):
    pad = "=" * ((8 - len(b32_secret) % 8) % 8)
    key = base64.b32decode(b32_secret + pad)
    mac = hmac.new(key, struct.pack(">Q", step), hashlib.sha1).digest()
    off = mac[19] & 0x0F
    code = ((mac[off] & 0x7F) << 24) | (mac[off + 1] << 16) | (mac[off + 2] << 8) | mac[off + 3]
    return f"{code % 1_000_000:06d}"


def probe_fail_closed_without_factory():
    res = run(f"docker run --rm --name {FAIL_CONTAINER} -e PORT=18081 {IMAGE}", check=False)
    combined = res.stdout + res.stderr
    assert res.returncode != 0, f"expected non-zero exit without factory, got {res.returncode}"
    assert "FATAL: configure at least one real SweepFactory address" in combined, combined[-400:]

    stale_hash = "0xde35543700000000000000000000000000000000000000000000000000000000"
    res2 = run(
        f"docker run --rm --name {FAIL_CONTAINER}-hash -e PORT=18082 -e ALLOW_DEV_DEFAULTS=true "
        f"-e INIT_CODE_HASH={stale_hash} {IMAGE}",
        check=False,
    )
    c2 = res2.stdout + res2.stderr
    assert res2.returncode != 0, f"expected non-zero exit with stale INIT_CODE_HASH, got {res2.returncode}"
    assert "stale or invalid INIT_CODE_HASH" in c2, c2[-400:]
    print("[PASS] probe_fail_closed_without_factory")


def start_hardened_container():
    run(f"docker rm -f {CONTAINER}", check=False)
    run(
        f"docker run -d --name {CONTAINER} --security-opt no-new-privileges:true "
        f"-p 127.0.0.1:18080:8080 -e PORT=8080 -e SETUP_TOKEN={SETUP_TOKEN} "
        f"-e ALLOW_DEV_DEFAULTS=true {IMAGE}"
    )
    for _ in range(45):
        try:
            st, _, data = req("GET", "/health")
            if st == 200 and data == {"status": "ok"}:
                return
        except Exception:
            pass
        time.sleep(1)
    logs = run(f"docker logs --tail 50 {CONTAINER}", check=False).stdout
    raise AssertionError(f"container did not become healthy in 45s:\n{logs}")


def probe_non_root_scram_secret_perms():
    ps_out = run(f"docker exec {CONTAINER} ps -eo user,comm").stdout
    assert any("sweepro" in line and "sweeproute-node" in line for line in ps_out.splitlines()), ps_out
    hba = run(f"docker exec {CONTAINER} grep -E '^host' /data/postgres/pg_hba.conf").stdout
    assert "scram-sha-256" in hba and "trust" not in hba, hba
    perms = run(f"docker exec {CONTAINER} stat -c '%a %U:%G %n' /data/.pg_password /data/.session_secret /data/.secret_master_key /data/secrets").stdout
    assert "600 root:root /data/.pg_password" in perms, perms
    assert "600 root:root /data/.session_secret" in perms, perms
    # Encrypted provider: master key outside the secret directory,
    # readable only by the app user; secret directory itself 700.
    assert "600 sweeproute:sweeproute /data/.secret_master_key" in perms, perms
    assert "700 sweeproute:sweeproute /data/secrets" in perms, perms
    print("[PASS] probe_non_root_scram_secret_perms")


def probe_security_headers_and_cors():
    st, hdrs, data = req("GET", "/health")
    assert st == 200 and data == {"status": "ok"}, (st, data)
    lh = {k.lower(): v for k, v in hdrs.items()}
    csp = lh.get("content-security-policy", "")
    assert csp == (
        "default-src 'self'; script-src 'self'; style-src 'self'; "
        "img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'"
    ), csp
    assert lh.get("x-frame-options") == "DENY", lh
    assert lh.get("x-content-type-options") == "nosniff", lh
    assert lh.get("referrer-policy") == "no-referrer", lh
    assert "access-control-allow-origin" not in lh, lh
    print("[PASS] probe_security_headers_and_cors")


def probe_checkout_ui_contract():
    # F0 (PR 327): the dashboard is the framework app now (web/src).
    # The security invariants this probe exists for are unchanged and
    # are asserted over the new sources: no browser web storage, no
    # inline handlers in the entry page, no unsafe DOM sinks anywhere
    # in the web sources. The backend pins (checkout.rs / qr.rs) are
    # unchanged. The vanilla page pins that used to live here — the
    # checkout template fields and client lines, the escrow title and
    # warning, the sweep form, the setup form, the /app.js and
    # /escrow.js script tags — pinned pages the frontend migration
    # ports in packets F1 (setup and login), F2 (escrow, sweeps) and F6
    # (checkout); each of those packets re-pins its page here as part
    # of its own proof, the same way db53d1e re-pointed these probes
    # when the frontend shape last changed.
    root = Path(__file__).resolve().parent.parent
    html = (root / "web" / "index.html").read_text(encoding="utf-8")
    api = (root / "src" / "api" / "checkout.rs").read_text(encoding="utf-8")
    qr = (root / "src" / "qr.rs").read_text(encoding="utf-8")
    web_root = root / "web"
    web_files = [web_root / "index.html"]
    web_files += [
        p for p in (web_root / "src").rglob("*")
        if p.is_file() and p.suffix in (".ts", ".tsx", ".css")
    ]
    web_files += list((web_root / "scripts").glob("*.mjs"))
    web_text = "\n".join(p.read_text(encoding="utf-8") for p in web_files)

    assert "localStorage" not in web_text and "sessionStorage" not in web_text
    assert not re.search(r"\bon(click|submit|change|load)\s*=", html, re.I)
    assert not re.search(r"innerHTML|outerHTML|document\.write", web_text)
    assert "remainingAmount" in api
    assert "crate::qr::remaining_amount" in api
    assert '"cancelled"' in qr
    # F1 re-pins the standalone auth pages here, as the note above
    # promised: the setup and login forms are framework pages now,
    # wired to the same auth routes with the retired wording.
    assert "/api/auth/setup" in web_text
    assert "/api/auth/login" in web_text
    assert "Setup token from the server" in web_text
    assert "Sign in securely" in web_text
    assert "There is no email reset yet" in web_text
    # F2 re-pins the Money Core pages here, as the note above
    # promised: the escrow page carries its retired title and the
    # old-wallet warning, the sweeps page its queue action, and the
    # money pages are wired to the same backend routes.
    assert "Escrowed Funds" in web_text
    assert "OLD beneficiary wallet" in web_text
    assert "does NOT move escrow" in web_text
    assert "Queue sweep batch" in web_text
    assert "/api/payments" in web_text
    assert "/api/sweeps/trigger" in web_text
    assert "/api/watcher/status" in web_text
    assert "/api/escrow" in web_text
    # F3 re-pins the Merchants and Projects pages here: the merchant
    # list carries its remove action and removal wording, the shared
    # merchant form its shown-once secrets block, and the sweep
    # settings page its save action, all wired to the same backend
    # routes (project create/list, enable/disable, sweep-settings).
    assert "Remove merchant" in web_text
    assert "Old paid deposits still sweep to the merchant wallet" in web_text
    assert "Save these now. They are shown once only." in web_text
    assert "Save sweep settings" in web_text
    assert "/api/projects" in web_text
    assert "/sweep-settings" in web_text
    assert "/disable" in web_text
    assert "/enable" in web_text
    # F4 re-pins the Overview remainders, Connect and Admin pages
    # here: health in plain words, the backup freshness line, the
    # collector veto action, the shown-once rotation and webhook
    # secrets, the delivery retry, the invite and two-factor
    # actions, all wired to the same backend routes.
    assert "No customer money or private keys are held on this node" in web_text
    assert "No alerts. Everything looks calm." in web_text
    assert "Newest backup is {hours} hour(s) old." in web_text
    assert "Veto this change" in web_text
    assert "Save this new key now. It is shown once only." in web_text
    assert "Save this webhook secret now. It is shown once only." in web_text
    assert "Retry delivery" in web_text
    assert "Invite user" in web_text
    assert "Verify and turn on two-factor" in web_text
    assert "/api/alerts" in web_text
    assert "/api/backup/status" in web_text
    assert "/api/platform-collector/veto" in web_text
    assert "/api/webhooks/deliveries" in web_text
    assert "/api/users" in web_text
    assert "/api/auth/totp/setup" in web_text
    # F5 re-pins the off-ramp pages here: the wallet page carries
    # its convert action, the one-signature step and the missing
    # wallet wording, the conversions page its no-fee final line,
    # all wired to the same backend routes (the exchange
    # connection and its approval pair, the balances, the jobs
    # and the transfer record).
    assert "Convert to bank" in web_text
    assert "Sign the transfer in your wallet" in web_text
    assert "No browser wallet found" in web_text
    assert "SweepRoute charged no fee on this conversion" in web_text
    assert "/offramp/connection" in web_text
    assert "/approve-change" in web_text
    assert "/offramp/balances" in web_text
    assert "/offramp/jobs" in web_text
    assert "/transfer" in web_text
    # The framework entry is a root element and a module script;
    # every panel renders from the app, nothing else is static.
    assert '<div id="root"></div>' in html
    assert '<script type="module"' in html
    print("[PASS] probe_checkout_ui_contract")


def probe_setup_token_and_password_policy():
    st, _, data = req("GET", "/api/auth/setup-status")
    assert st == 200 and data["initialized"] is False and data["requiresSetupToken"] is True
    assert req("POST", "/api/auth/setup", {
        "setupToken": "wrong", "tenantName": "Acme", "mode": "hybrid",
        "email": "root@example.com", "password": ROOT_PW
    })[0] == 403
    assert req("POST", "/api/auth/setup", {
        "setupToken": SETUP_TOKEN, "tenantName": "Acme", "mode": "hybrid",
        "email": "root@example.com", "password": "short"
    })[0] == 400
    st, shdrs, data = req("POST", "/api/auth/setup", {
        "setupToken": SETUP_TOKEN, "tenantName": "Acme", "mode": "hybrid",
        "operatorCollector": "0x0000000000000000000000000000000000000002",
        "email": "root@example.com", "password": ROOT_PW
    })
    assert st == 201 and data.get("token"), (st, data)
    sc = {k.lower(): v for k, v in shdrs.items()}.get("set-cookie", "")
    assert "sr_session=" in sc and "HttpOnly" in sc and "SameSite=Strict" in sc, f"missing HttpOnly cookie: {sc}"
    print("[PASS] probe_setup_token_and_password_policy")
    return data["token"], data["tenant"]["id"]


def probe_login_rate_limit():
    email = f"rate-limit-{uuid.uuid4()}@example.invalid"
    for attempt in range(5):
        status = req("POST", "/api/auth/login", {
            "email": email, "password": "invalid"
        })[0]
        assert status == 401, f"login attempt {attempt + 1} unexpectedly returned {status}"
    assert req("POST", "/api/auth/login", {
        "email": email, "password": "invalid"
    })[0] == 429
    print("[PASS] probe_login_rate_limit")


def probe_health_minimal_unauthenticated(root_token):
    # C15.E1: public health is exactly {"status": "ok"} — no service,
    # version, worker, database, cache, custody, chain or URL detail.
    st, _, data = req("GET", "/health")
    assert st == 200 and data == {"status": "ok"}, (st, data)
    # C15.E2: supplied-but-invalid credentials are rejected, not downgraded.
    st, _, data = req("GET", "/health", headers={"Authorization": "Bearer invalid-token"})
    assert st == 401, (st, data)
    assert not ({"postgres", "valkey", "chains", "custody", "service"} & set(data)), data
    # Authenticated session gets component detail, still no version/service.
    st, _, data = req("GET", "/health", headers={"Authorization": f"Bearer {root_token}"})
    assert st == 200 and data["status"] == "ok", (st, data)
    assert data["postgres"] is True and "valkey" not in data, data  # C26.E2
    assert isinstance(data["chains"], list), data
    assert "service" not in data and "version" not in data, data
    # Internal cloud endpoint URLs require authentication.
    assert req("GET", "/api/cloud/status")[0] == 401
    assert req("GET", "/api/cloud/status", headers={"Authorization": "Bearer invalid-token"})[0] == 401
    st, _, data = req("GET", "/api/cloud/status", headers={"Authorization": f"Bearer {root_token}"})
    assert st == 200 and "endpoints" in data and "healthy" in data, (st, data)
    print("[PASS] probe_health_minimal_unauthenticated")


def probe_auth_and_viewer_rbac(root_token):
    auth = {"Authorization": f"Bearer {root_token}"}
    assert req("GET", "/api/sweeps")[0] == 401
    assert req("GET", "/api/watcher/status")[0] == 401
    assert req("POST", "/api/v1/invoices", {"chainId": 84532, "orderId": "noauth", "baseAmount": "50000000"})[0] == 401

    st, _, _ = req("POST", "/api/users", {"email": "viewer@example.com", "password": VIEWER_PW, "role": "viewer"}, auth)
    assert st == 201, f"viewer invite failed: {st}"
    st, _, ldata = req("POST", "/api/auth/login", {"email": "viewer@example.com", "password": VIEWER_PW})
    assert st == 200 and ldata.get("token")
    vauth = {"Authorization": f"Bearer {ldata['token']}"}
    assert req("POST", "/api/payments", {
        "projectId": str(uuid.uuid4()), "chainId": 84532, "orderId": "v-1", "baseAmount": "50000000"
    }, vauth)[0] == 403
    print("[PASS] probe_auth_and_viewer_rbac")


def _refresh_cookie(headers):
    # Refresh token is HttpOnly-cookie-only, never in the JSON body.
    raw = "\n".join(v for k, v in headers.items() if k.lower() == "set-cookie")
    for line in raw.splitlines():
        if line.startswith("sr_refresh="):
            assert "HttpOnly" in line, line
            return line.split(";", 1)[0].split("=", 1)[1]
    raise AssertionError(f"sr_refresh cookie missing: {raw!r}")


def probe_refresh_rotation_replay_revokes_family():
    # Unknown refresh token: 401, revokes nothing (checked again below via a live family).
    assert req("POST", "/api/auth/refresh", {"refreshToken": "sr_refresh_" + "00" * 32})[0] == 401
    st, hdrs, ldata = req("POST", "/api/auth/login", {"email": "viewer@example.com", "password": VIEWER_PW})
    assert st == 200 and ldata.get("token") and "refreshToken" not in ldata, (st, ldata)
    access1, refresh1 = ldata["token"], _refresh_cookie(hdrs)
    assert refresh1 != access1 and len(refresh1) >= 64, refresh1
    # Only the SHA-256 hash is stored, never the plaintext refresh token.
    digest = hashlib.sha256(refresh1.encode()).hexdigest()
    stored = psql(f"SELECT count(*) FROM refresh_tokens WHERE token_hash = '{digest}';").stdout.strip()
    plain = psql(f"SELECT count(*) FROM refresh_tokens WHERE token_hash = '{refresh1}';").stdout.strip()
    assert stored == "1" and plain == "0", (stored, plain)
    assert req("GET", "/api/overview", headers={"Authorization": f"Bearer {access1}"})[0] == 200
    # Normal rotation: single use, new pair, same family still usable.
    st, hdrs, rdata = req("POST", "/api/auth/refresh", {"refreshToken": refresh1})
    assert st == 200 and rdata.get("token") and "refreshToken" not in rdata, (st, rdata)
    access2, refresh2 = rdata["token"], _refresh_cookie(hdrs)
    assert refresh2 != refresh1
    assert req("GET", "/api/overview", headers={"Authorization": f"Bearer {access2}"})[0] == 200
    # Replay of the rotated token revokes the whole family + writes an audit row.
    assert req("POST", "/api/auth/refresh", {"refreshToken": refresh1})[0] == 401
    assert req("POST", "/api/auth/refresh", {"refreshToken": refresh2})[0] == 401, "current refresh must die with family"
    assert req("GET", "/api/overview", headers={"Authorization": f"Bearer {access2}"})[0] == 401, "family access token must die"
    assert req("GET", "/api/overview", headers={"Authorization": f"Bearer {access1}"})[0] == 401
    audits = psql("SELECT count(*) FROM audit_logs WHERE action = 'auth.refresh_replay_revoked';").stdout.strip()
    assert int(audits) >= 1, audits
    # A fresh login is a new family and works; logout revokes it.
    st, hdrs, l2 = req("POST", "/api/auth/login", {"email": "viewer@example.com", "password": VIEWER_PW})
    assert st == 200 and "refreshToken" not in l2, (st, l2)
    refresh3 = _refresh_cookie(hdrs)
    assert req("POST", "/api/auth/logout", {"refreshToken": refresh3},
               {"Authorization": f"Bearer {l2['token']}"})[0] == 200
    assert req("POST", "/api/auth/refresh", {"refreshToken": refresh3})[0] == 401
    assert req("GET", "/api/overview", headers={"Authorization": f"Bearer {l2['token']}"})[0] == 401
    print("[PASS] probe_refresh_rotation_replay_revokes_family")


def probe_ssrf_and_project_validation(root_token):
    auth = {"Authorization": f"Bearer {root_token}"}
    assert req("POST", "/api/projects", {
        "name": "SSRF", "recipientAddress": "0x0000000000000000000000000000000000000003",
        "webhookUrl": "http://169.254.169.254/latest/meta-data"
    }, auth)[0] == 400
    assert req("POST", "/api/projects", {
        "name": "BadMode", "recipientAddress": "0x0000000000000000000000000000000000000003",
        "feePayerMode": "nobody_pays"
    }, auth)[0] == 400
    st, _, pdata = req("POST", "/api/projects", {
        "name": "Store <b>XSS</b>",
        "recipientAddress": "0x0000000000000000000000000000000000000003",
        "feePayerMode": "merchant_absorbs",
        "operatorFeeBps": 200,
    }, auth)
    assert st == 201 and pdata["apiKey"].startswith("sr_live_"), (st, pdata)
    print("[PASS] probe_ssrf_and_project_validation")
    return pdata["project"]["id"], pdata["apiKey"]


def probe_api_key_invoice_and_non_seizing(api_key):
    assert req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "tiny-1", "baseAmount": "500000"
    }, {"X-API-Key": api_key})[0] == 400
    st, _, idata = req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": " inv-1001 ", "baseAmount": "50000000",
        "expiresMinutes": 60, "feePayerMode": "customer_pays",
        "flatFeeUsdMicros": 0, "platformFeeBps": 0, "operatorFeeBps": 0,
    }, {"X-API-Key": api_key})
    assert st == 201 and idata["payment"]["depositAddress"].startswith("0x"), (st, idata)
    pid = idata["payment"]["id"]
    assert idata["payment"]["orderId"] == "inv-1001", idata["payment"]
    assert idata["payment"]["feePayerMode"] == "merchant_absorbs", idata["payment"]
    assert int(idata["payment"]["platformFee"]) > 0, idata["payment"]
    assert int(idata["payment"]["operatorFee"]) > 0, idata["payment"]
    ttl = psql(
        f"SELECT floor(extract(epoch FROM (expires_at-created_at)))::int "
        f"FROM payments WHERE id='{pid}';"
    )
    assert ttl.returncode == 0, ttl.stderr
    assert 3590 <= int(ttl.stdout.strip()) <= 3600, ttl.stdout
    qst, qhdrs, qbody = req("GET", f"/api/checkout/{pid}/qr.svg")
    qct = qhdrs.get("content-type", qhdrs.get("Content-Type", ""))
    qcc = qhdrs.get("cache-control", qhdrs.get("Cache-Control", ""))
    assert qst == 200 and "image/svg+xml" in qct and "no-store" in qcc and "<svg" in qbody, (qst, qct, qcc)
    print("[PASS] probe_api_key_invoice_and_non_seizing")
    return pid


def probe_duplicate_order_id_conflict(api_key):
    assert req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "inv-1001", "baseAmount": "90000000"
    }, {"X-API-Key": api_key})[0] == 409
    print("[PASS] probe_duplicate_order_id_conflict")


def probe_reorg_ledger_and_exact_once_sweep(root_token, payment_id, api_key):
    auth = {"Authorization": f"Bearer {root_token}"}
    ev1, ev2 = str(uuid.uuid4()), str(uuid.uuid4())
    tx_hash = "0x" + "ab" * 32
    r1 = psql(
        f"INSERT INTO deposit_events (id, payment_id, chain_id, tx_hash, log_index, block_number, amount, removed) "
        f"VALUES ('{ev1}', '{payment_id}', 84532, '{tx_hash}', 0, 100, '50000000', false);"
    )
    assert r1.returncode == 0, r1.stderr
    # Duplicate (chain_id, tx_hash, log_index) MUST be rejected by UNIQUE constraint
    r_dup = psql(
        f"INSERT INTO deposit_events (id, payment_id, chain_id, tx_hash, log_index, block_number, amount, removed) "
        f"VALUES ('{ev2}', '{payment_id}', 84532, '{tx_hash}', 0, 100, '50000000', false);"
    )
    assert r_dup.returncode != 0, "duplicate deposit_event must fail UNIQUE constraint"

    # Mark payment complete (matching confirmed watcher transition) and verify exact-once sweep
    assert psql(f"UPDATE payments SET status='complete', received_amount='50000000' WHERE id='{payment_id}';").returncode == 0
    st, _, t1 = req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)
    assert st == 200 and t1["queued"] is True and t1["batch"]["calldata"].startswith("0xde7b4662"), (st, t1)
    bid = t1["batch"]["id"]

    # Second trigger while locked MUST NOT double-queue
    st, _, t2 = req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)
    assert st == 200 and t2["queued"] is False, (st, t2)
    # C8 DB proof: exactly one batch row claims this payment, exactly once.
    out = psql(f"SELECT count(*) FROM sweep_batches b JOIN payments p ON p.sweep_batch_id=b.id WHERE p.id='{payment_id}';").stdout.strip()
    assert out == "1", out
    out = psql(f"SELECT sweep_batch_id FROM payments WHERE id='{payment_id}';").stdout.strip()
    assert out == bid, (out, bid)

    # P0-1: queued -> confirmed MUST be rejected (409) before submission
    assert req("POST", f"/api/sweeps/{bid}/confirmed", {"txHash": tx_hash}, auth)[0] == 409

    # Full lifecycle: submitted -> confirm-without-tx MUST be rejected (400) -> wrong txHash (409) -> unverified confirm (503/409)
    assert req("POST", f"/api/sweeps/{bid}/submitted", {"txHash": tx_hash}, auth)[0] == 200
    assert req("POST", f"/api/sweeps/{bid}/confirmed", {}, auth)[0] == 400
    wrong_tx = "0x" + "cd" * 32
    assert req("POST", f"/api/sweeps/{bid}/confirmed", {"txHash": wrong_tx}, auth)[0] == 409
    assert req("POST", f"/api/sweeps/{bid}/confirmed", {"txHash": tx_hash}, auth)[0] in (409, 503)
    # P0-2: manual requeue after broadcast MUST be rejected (409)
    assert req("POST", f"/api/sweeps/{bid}/requeue", {"reason": "manual after submit"}, auth)[0] == 409
    # Still locked — second trigger must NOT double-queue
    assert req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)[2]["queued"] is False

    # Verify failed batch requeue unlocks payment cleanly
    st, _, id2 = req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "inv-requeue", "baseAmount": "50000000"
    }, {"X-API-Key": api_key})
    assert st == 201
    p2 = id2["payment"]["id"]
    assert psql(f"UPDATE payments SET status='complete', received_amount='50000000' WHERE id='{p2}';").returncode == 0
    b2 = req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)[2]["batch"]["id"]
    assert req("POST", f"/api/sweeps/{b2}/requeue", {"reason": "simulated revert"}, auth)[0] == 200
    b3 = req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)[2]
    assert b3["queued"] is True and b3["batch"]["id"] != b2, b3
    print("[PASS] probe_reorg_ledger_and_exact_once_sweep")


def probe_cross_project_same_order_distinct_deposit(root_token, api_key):
    """C9: same orderId under two projects derives distinct deposit addresses."""
    auth = {"Authorization": f"Bearer {root_token}"}
    st, _, p2 = req("POST", "/api/projects", {
        "name": "Second Store",
        "recipientAddress": "0x0000000000000000000000000000000000000003",
        "feePayerMode": "merchant_absorbs",
        "operatorFeeBps": 200,
    }, auth)
    assert st == 201, (st, p2)
    body = {"chainId": 84532, "orderId": "shared-order-1", "baseAmount": "50000000"}
    st1, _, i1 = req("POST", "/api/v1/invoices", body, {"X-API-Key": api_key})
    st2, _, i2 = req("POST", "/api/v1/invoices", body, {"X-API-Key": p2["apiKey"]})
    assert st1 == 201 and st2 == 201, (st1, i1, st2, i2)
    a1 = i1["payment"]["depositAddress"].lower()
    a2 = i2["payment"]["depositAddress"].lower()
    assert a1 != a2, (a1, a2)
    print("[PASS] probe_cross_project_same_order_distinct_deposit")


def probe_checkout_qr_http_and_csp(api_key):
    """C17 HTTP/DB production path: QR 200 + CSP, exact branches, fail-closed 409/400."""
    st, _, idata = req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "qr-http-1", "baseAmount": "50000000"
    }, {"X-API-Key": api_key})
    assert st == 201, (st, idata)
    pid = idata["payment"]["id"]
    st, _, checkout = req("GET", f"/api/checkout/{pid}")
    assert st == 200 and checkout["payment"]["remainingAmount"] == "50000000", checkout
    assert psql(
        f"UPDATE payments SET received_amount='12345000' WHERE id='{pid}';"
    ).returncode == 0
    st, _, checkout = req("GET", f"/api/checkout/{pid}")
    assert st == 200 and checkout["payment"]["remainingAmount"] == "37655000", checkout
    st, hdrs, body = req("GET", f"/api/checkout/{pid}/qr.svg")
    csp = hdrs.get("content-security-policy", hdrs.get("Content-Security-Policy", ""))
    assert st == 200 and "<svg" in body, (st, body[:200])
    assert "default-src 'self'" in csp and "img-src 'self' data:" in csp, csp
    st, _, body = req("GET", f"/api/checkout/{pid}/qr.svg?mode=address")
    assert st == 200 and "<svg" in body, st
    # Partial payment is payable and overpaid/zero are not.
    assert psql(f"UPDATE payments SET received_amount='20000000', status='scanning' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 200
    assert psql(f"UPDATE payments SET received_amount='60000000', status='pending' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 409
    assert psql(f"UPDATE payments SET received_amount='50000000', status='pending' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 409
    # Expired by clock, distinct from closed status: neither serves QR.
    assert psql(f"UPDATE payments SET expires_at=now()-interval '1 minute', status='pending', received_amount='0' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 409
    # Closed and cancelled statuses: no payable QR.
    assert psql(f"UPDATE payments SET expires_at=now()-interval '1 minute' WHERE id='{pid}';").returncode == 0
    assert psql(f"UPDATE payments SET status='complete', received_amount='50000000', expires_at=now()+interval '1 hour' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 409
    assert psql(f"UPDATE payments SET status='cancelled', received_amount='0', expires_at=now()+interval '1 hour' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 409
    # Wrong persisted chain/token cannot be injected into a payable QR.
    assert psql(f"UPDATE payments SET status='pending', received_amount='0', chain_id=1, expires_at=now()+interval '1 hour' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 400
    assert psql(f"UPDATE payments SET chain_id=84532, token_address='0x0000000000000000000000000000000000000001' WHERE id='{pid}';").returncode == 0
    assert req("GET", f"/api/checkout/{pid}/qr.svg")[0] == 400
    assert req("GET", "/api/checkout/00000000-0000-0000-0000-000000000000/qr.svg")[0] == 404
    print("[PASS] probe_checkout_qr_http_and_csp")


def probe_tenant_isolation_on_sweeps(root_token):
    auth = {"Authorization": f"Bearer {root_token}"}
    other_tenant = str(uuid.uuid4())
    other_batch = str(uuid.uuid4())
    assert psql(
        f"INSERT INTO tenants (id, name, mode) VALUES ('{other_tenant}', 'OtherCo', 'merchant');"
        f"INSERT INTO sweep_batches (id, tenant_id, chain_id, status, item_count) "
        f"VALUES ('{other_batch}', '{other_tenant}', 84532, 'queued', 1);"
    ).returncode == 0
    st, _, data = req("GET", "/api/sweeps", headers=auth)
    assert st == 200 and all(b["id"] != other_batch for b in data["batches"]), data
    assert req("POST", f"/api/sweeps/{other_batch}/requeue", {"reason": "idor"}, auth)[0] == 404
    print("[PASS] probe_tenant_isolation_on_sweeps")


def probe_totp_password_check_and_replay_rejection(root_token):
    auth = {"Authorization": f"Bearer {root_token}"}
    assert req("POST", "/api/auth/totp/setup", {"password": "wrong"}, auth)[0] == 401
    st, _, tdata = req("POST", "/api/auth/totp/setup", {"password": ROOT_PW}, auth)
    assert st == 200 and tdata.get("base32Secret")
    old_b32 = tdata["base32Secret"]
    code = totp(old_b32, int(time.time()) // 30)
    assert req("POST", "/api/auth/totp/verify", {"code": code}, auth)[0] == 200
    assert req("POST", "/api/auth/login", {
        "email": "root@example.com", "password": ROOT_PW, "totpCode": code
    })[0] == 401

    def psql1(sql):
        res = psql(sql)
        assert res.returncode == 0, res.stderr
        return res.stdout.strip()

    def reset_step():
        # Test-only: allow re-presenting current-step codes across phases.
        psql1("UPDATE users SET last_totp_step = 0 WHERE email = 'root@example.com';")

    def cur_code(b32):
        return totp(b32, int(time.time()) // 30)

    active_ref = psql1("SELECT totp_secret_ref FROM users WHERE email = 'root@example.com';")
    assert active_ref.startswith("secret://file/"), active_ref
    # Stage a replacement: old stays active, DB holds pending ref+fp+expiry only.
    reset_step()
    st, _, tdata = req("POST", "/api/auth/totp/setup",
                       {"password": ROOT_PW, "currentCode": cur_code(old_b32)}, auth)
    assert st == 200 and tdata.get("pending") is True, (st, tdata)
    new_b32 = tdata["base32Secret"]
    row = psql1(
        "SELECT totp_secret_ref, totp_pending_secret_ref, "
        "totp_pending_secret_fingerprint IS NOT NULL, "
        "totp_pending_expires_at > now(), (SELECT count(*) FROM information_schema.columns WHERE "
        "(table_name = 'users' AND column_name = 'totp_secret_hex') OR "
        "(table_name = 'projects' AND column_name = 'webhook_secret')) = 0, totp_enabled "
        "FROM users WHERE email = 'root@example.com';")
    parts = row.split("|")
    assert parts[0] == active_ref, row  # active unchanged
    assert parts[1].startswith("secret://file/") and parts[1] != active_ref, row
    assert parts[2:] == ["t", "t", "t", "t"], row
    # Wrong pending code does not replace; old code still logs in.
    valid_new = {totp(new_b32, int(time.time()) // 30 + d) for d in (-1, 0, 1)}
    wrong = next(c for c in ("000000", "111111", "222222", "333333") if c not in valid_new)
    assert req("POST", "/api/auth/totp/verify", {"code": wrong}, auth)[0] == 400
    reset_step()
    assert req("POST", "/api/auth/login", {
        "email": "root@example.com", "password": ROOT_PW, "totpCode": cur_code(old_b32)
    })[0] == 200
    # Expired pending cannot promote.
    psql1("UPDATE users SET totp_pending_expires_at = now() - interval '1 second' "
          "WHERE email = 'root@example.com';")
    reset_step()
    assert req("POST", "/api/auth/totp/verify", {"code": cur_code(new_b32)}, auth)[0] == 400
    # Restage and promote with the new code; then old fails, new works.
    reset_step()
    st, _, tdata = req("POST", "/api/auth/totp/setup",
                       {"password": ROOT_PW, "currentCode": cur_code(old_b32)}, auth)
    assert st == 200 and tdata.get("pending") is True, (st, tdata)
    new2_b32 = tdata["base32Secret"]
    pending_ref = psql1("SELECT totp_pending_secret_ref FROM users WHERE email = 'root@example.com';")
    reset_step()
    assert req("POST", "/api/auth/totp/verify", {"code": cur_code(new2_b32)}, auth)[0] == 200
    row = psql1(
        "SELECT totp_secret_ref, totp_pending_secret_ref IS NULL, (SELECT count(*) FROM information_schema.columns WHERE "
        "(table_name = 'users' AND column_name = 'totp_secret_hex') OR "
        "(table_name = 'projects' AND column_name = 'webhook_secret')) = 0 "
        "FROM users WHERE email = 'root@example.com';")
    assert row.split("|") == [pending_ref, "t", "t"], row
    reset_step()
    assert req("POST", "/api/auth/login", {
        "email": "root@example.com", "password": ROOT_PW, "totpCode": cur_code(old_b32)
    })[0] == 401
    reset_step()
    assert req("POST", "/api/auth/login", {
        "email": "root@example.com", "password": ROOT_PW, "totpCode": cur_code(new2_b32)
    })[0] == 200
    reset_step()
    disable_codes = {totp(new2_b32, int(time.time()) // 30 + d) for d in (-1, 0, 1)}
    wrong_disable_code = next(c for c in ("000000", "111111", "222222", "333333")
                              if c not in disable_codes)
    assert req("POST", "/api/auth/totp/disable",
               {"password": ROOT_PW, "code": wrong_disable_code}, auth)[0] == 401
    reset_step()
    st, _, pending = req("POST", "/api/auth/totp/setup",
                         {"password": ROOT_PW, "currentCode": cur_code(new2_b32)}, auth)
    assert st == 200 and pending.get("pending") is True, (st, pending)
    active_ref = psql1("SELECT totp_secret_ref FROM users WHERE email = 'root@example.com';")
    pending_ref = psql1("SELECT totp_pending_secret_ref FROM users WHERE email = 'root@example.com';")
    assert active_ref.startswith("secret://file/") and pending_ref.startswith("secret://file/")
    reset_step()
    st, _, disabled = req("POST", "/api/auth/totp/disable",
                         {"password": ROOT_PW, "code": cur_code(new2_b32)}, auth)
    assert st == 200 and disabled.get("totpEnabled") is False, (st, disabled)
    row = psql1(
        "SELECT totp_secret_ref IS NULL, totp_pending_secret_ref IS NULL, totp_enabled "
        "FROM users WHERE email = 'root@example.com';")
    assert row == "t|t|f", row
    for reference in (active_ref, pending_ref):
        name = reference.rsplit("/", 1)[1]
        removed = subprocess.run(
            ["docker", "exec", CONTAINER, "test", "!", "-e", f"/data/secrets/{name}"],
            capture_output=True,
        )
        assert removed.returncode == 0, f"disabled TOTP secret file remains: {name}"
    print("[PASS] probe_totp_password_check_and_replay_rejection")


def probe_escrow_claim_dashboard_and_calldata(root_token):
    # C18.E1/E2: escrow API is auth-gated, dashboard carries the old-wallet
    # warning, escrow module served XSS-free with exact claim selector.
    assert req("GET", "/api/escrow")[0] == 401
    auth = {"Authorization": f"Bearer {root_token}"}
    st, _, data = req("GET", "/api/escrow", headers=auth)
    assert st == 200 and isinstance(data.get("rows"), list), data
    for row in data["rows"]:
        assert row["factory"].startswith("0x") and row["beneficiary"].startswith("0x")
        assert row["pending"] is None or str(row["pending"]).isdigit(), row
    # F0 (PR 327): the dashboard is the framework SPA. The shell is
    # served at / and every registered route falls back to it, and the
    # built bundle is served from the embed. The escrow panel itself
    # ports in migration packet F2, which re-pins the rendered title,
    # the old-wallet warning and the exact claim selector against the
    # ported page; the API half above keeps proving C18's auth gating
    # and row shape here in the meantime.
    st, _, html = req("GET", "/")
    assert st == 200 and '<div id="root"></div>' in html, html[:400]
    st, _, escrow_html = req("GET", "/escrow")
    assert st == 200 and '<div id="root"></div>' in escrow_html, escrow_html[:400]
    m = re.search(r'src="(/assets/[^"]+\.js)"', html)
    assert m, html[:400]
    st, _, _bundle = req("GET", m.group(1))
    assert st == 200
    print("[PASS] probe_escrow_claim_dashboard_and_calldata")


def probe_backup_restore_drill():
    # C25.E1/E2: backup to file, restore into scratch DB, verify, drop it.
    # Live DB is never the drill target.
    run(f"docker exec {CONTAINER} /usr/local/bin/sweeproute-backup.sh /data/backups/drill.sql.gz")
    run(f"docker exec {CONTAINER} test -f /data/backups/drill.sql.gz.sha256")
    # C13/C25: secret-manager archive rides with the database backup.
    run(f"docker exec {CONTAINER} test -f /data/backups/drill.sql.gz.secrets.tar.gz")
    run(f"docker exec {CONTAINER} test -f /data/backups/drill.sql.gz.secrets.tar.gz.sha256")
    # Live restore without confirm must refuse.
    bad = run(f"docker exec {CONTAINER} /usr/local/bin/sweeproute-restore.sh /data/backups/drill.sql.gz", check=False)
    assert bad.returncode != 0 and "SWEEPROUTE_RESTORE_CONFIRM" in (bad.stdout + bad.stderr), bad.stdout + bad.stderr
    run(f"docker exec -e SWEEPROUTE_RESTORE_DB=sweeproute_drill {CONTAINER} /usr/local/bin/sweeproute-restore.sh /data/backups/drill.sql.gz")
    res = subprocess.run(
        ["docker", "exec", CONTAINER, "su", "-", "postgres", "-c",
         "psql -v ON_ERROR_STOP=1 -At -d sweeproute_drill -c \"SELECT count(*) FROM payments\""],
        text=True, capture_output=True)
    assert res.returncode == 0 and res.stdout.strip().isdigit(), res.stderr
    run(f"docker exec {CONTAINER} su - postgres -c \"dropdb sweeproute_drill\"")
    print("[PASS] probe_backup_restore_drill")


def probe_spa_xss_free_and_backup_sigterm():
    # F0 (PR 327): the dashboard is the framework SPA. This live half
    # now checks the shell and its bundle are served; the storage and
    # unsafe-sink invariants are enforced at source level by
    # probe_checkout_ui_contract and the static CI greps, because the
    # served bundle is framework code (React DOM uses innerHTML
    # internally and React Router keeps its own view-transition state
    # in sessionStorage), so string pins on the bundle would test the
    # framework, not this app. The setup form and sweep trigger form
    # this probe used to pin port in migration packets F1 and F2,
    # which re-pin them against the ported pages.
    st, _, html = req("GET", "/")
    assert st == 200 and '<div id="root"></div>' in html, html[:400]
    m = re.search(r'src="(/assets/[^"]+\.js)"', html)
    assert m, html[:400]
    st, _, _bundle = req("GET", m.group(1))
    assert st == 200
    backup = subprocess.run(
        ["docker", "exec", CONTAINER, "/usr/local/bin/sweeproute-backup.sh", "-"],
        capture_output=True,
        check=True,
    )
    assert len(backup.stdout) > 200, len(backup.stdout)
    hc = run(
        f"docker exec {CONTAINER} bash -c \"exec 3<>/dev/tcp/127.0.0.1/8080 && "
        f"printf 'GET /health HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n' >&3 && "
        f"grep -q '\\\"status\\\":\\\"ok\\\"' <&3\""
    )
    assert hc.returncode == 0
    stop = run(f"docker stop -t 15 {CONTAINER}")
    assert stop.returncode == 0
    logs = run(f"docker logs --tail 25 {CONTAINER}").stdout
    assert "all workers stopped cleanly" in logs, logs
    print("[PASS] probe_spa_xss_free_and_backup_sigterm")


def probe_c2_failure_rollback_no_row_mutation(root_token, api_key):
    auth = {"Authorization": f"Bearer {root_token}"}
    pay_before = int(psql("SELECT count(*) FROM payments;").stdout.strip())
    proj_before = int(psql("SELECT count(*) FROM projects;").stdout.strip())

    # 1. Unsupported chain/token -> 400
    assert req("POST", "/api/v1/invoices", {
        "chainId": 1, "orderId": "bad-chain", "baseAmount": "50000000"
    }, {"X-API-Key": api_key})[0] == 400
    # 2. Tiny / dust invoice -> 400
    assert req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "bad-dust", "baseAmount": "500000"
    }, {"X-API-Key": api_key})[0] == 400
    # 3. Invalid feePayerMode -> 400
    assert req("POST", "/api/projects", {
        "name": "BadFeeModeRollback",
        "recipientAddress": "0x0000000000000000000000000000000000000003",
        "feePayerMode": "nobody_pays"
    }, auth)[0] == 400
    # 4. Duplicate orderId -> 409
    assert req("POST", "/api/v1/invoices", {
        "chainId": 84532, "orderId": "inv-1001", "baseAmount": "90000000"
    }, {"X-API-Key": api_key})[0] == 409

    pay_after = int(psql("SELECT count(*) FROM payments;").stdout.strip())
    proj_after = int(psql("SELECT count(*) FROM projects;").stdout.strip())
    assert pay_after == pay_before, f"payments mutated on rejected requests: {pay_before} -> {pay_after}"
    assert proj_after == proj_before, f"projects mutated on rejected request: {proj_before} -> {proj_after}"
    print("[PASS] probe_c2_failure_rollback_no_row_mutation")


def probe_webhook_config_lease_retry_dead_letter(root_token, project_id, api_key):
    auth = {"Authorization": f"Bearer {root_token}"}
    # Configurable after creation: SSRF URL rejected, valid URL + rotation accepted, then cleared.
    assert req("PUT", f"/api/projects/{project_id}/webhook",
               {"webhookUrl": "http://169.254.169.254/latest/meta-data"}, auth)[0] == 400
    old_ref = psql(
        f"SELECT webhook_secret_ref FROM projects WHERE id='{project_id}';"
    ).stdout.strip()
    assert old_ref.startswith("secret://file/"), old_ref
    st, _, data = req("PUT", f"/api/projects/{project_id}/webhook",
                      {"webhookUrl": "https://merchant.example.com/hook", "rotateSecret": True}, auth)
    assert st == 200 and data["project"]["webhookUrl"] == "https://merchant.example.com/hook", (st, data)
    assert data.get("webhookSecret", "").startswith("whsec_"), data
    new_ref = psql(
        f"SELECT webhook_secret_ref FROM projects WHERE id='{project_id}';"
    ).stdout.strip()
    assert new_ref.startswith("secret://file/") and new_ref != old_ref, (old_ref, new_ref)
    old_name = old_ref.removeprefix("secret://file/")
    assert re.fullmatch(r"[A-Za-z0-9._-]{1,128}", old_name), old_ref
    assert run(f"docker exec {CONTAINER} test ! -e /data/secrets/{old_name}", check=False).returncode == 0, \
        "rotated webhook secret file was not removed"
    st, _, data = req("PUT", f"/api/projects/{project_id}/webhook", {"webhookUrl": None}, auth)
    assert st == 200 and data["project"]["webhookUrl"] is None, (st, data)
    assert "webhookSecret" not in data, data
    # Unknown project is tenant-scoped 404; viewer cannot configure or retry.
    assert req("PUT", f"/api/projects/{uuid.uuid4()}/webhook",
               {"webhookUrl": "https://merchant.example.com/hook"}, auth)[0] == 404
    st, _, ldata = req("POST", "/api/auth/login", {"email": "viewer@example.com", "password": VIEWER_PW})
    assert st == 200
    vauth = {"Authorization": f"Bearer {ldata['token']}"}
    assert req("PUT", f"/api/projects/{project_id}/webhook",
               {"webhookUrl": "https://merchant.example.com/hook"}, vauth)[0] == 403

    delivered_id, failed_id, leased_id = (str(uuid.uuid4()) for _ in range(3))
    r = psql(
        f"INSERT INTO webhook_deliveries (id, project_id, event_type, payload, attempts, status, delivered_at) "
        f"VALUES ('{delivered_id}', '{project_id}', 'payment.complete', '{{\"event\":\"payment.complete\"}}', 1, 'delivered', now());"
        f"INSERT INTO webhook_deliveries (id, project_id, event_type, payload, attempts, status, last_error, dead_lettered_at) "
        f"VALUES ('{failed_id}', '{project_id}', 'payment.complete', '{{\"event\":\"payment.complete\"}}', 6, 'failed', 'HTTP 500', now());"
        f"INSERT INTO webhook_deliveries (id, project_id, event_type, payload, attempts, status, next_retry_at, lease_token, lease_expires_at) "
        f"VALUES ('{leased_id}', '{project_id}', 'payment.complete', '{{\"event\":\"payment.complete\"}}', 0, 'pending', now() - interval '1 minute', '{uuid.uuid4()}', now() + interval '10 minutes');"
    )
    assert r.returncode == 0, r.stderr
    # Dead-letter is visible; delivered/pending cannot be resurrected; viewer cannot retry.
    st, _, data = req("GET", "/api/webhooks/deliveries", headers=auth)
    by_id = {d["id"]: d for d in data["deliveries"]}
    assert by_id[failed_id]["status"] == "failed" and by_id[failed_id]["deadLetteredAt"], by_id[failed_id]
    assert req("POST", f"/api/webhooks/deliveries/{delivered_id}/retry", {}, auth)[0] == 409
    assert req("POST", f"/api/webhooks/deliveries/{leased_id}/retry", {}, auth)[0] == 409
    assert req("POST", f"/api/webhooks/deliveries/{failed_id}/retry", {}, vauth)[0] == 403
    st, _, data = req("POST", f"/api/webhooks/deliveries/{failed_id}/retry", {}, auth)
    assert st == 200 and data["requeued"] is True, (st, data)
    st, _, data = req("GET", "/api/webhooks/deliveries", headers=auth)
    retried = {d["id"]: d for d in data["deliveries"]}[failed_id]
    assert retried["status"] == "pending" and retried["attempts"] in (0, 1) and retried["deadLetteredAt"] is None, retried

    # A delivery under an unexpired lease is not claimed again; after expiry it is.
    time.sleep(7)
    attempts = psql(f"SELECT attempts FROM webhook_deliveries WHERE id='{leased_id}';").stdout.strip()
    assert attempts == "0", f"leased delivery was claimed again, attempts={attempts}"
    assert psql(f"UPDATE webhook_deliveries SET lease_expires_at=now()-interval '1 second' WHERE id='{leased_id}';").returncode == 0
    for _ in range(15):
        attempts = psql(f"SELECT attempts FROM webhook_deliveries WHERE id='{leased_id}';").stdout.strip()
        if attempts not in ("", "0"):
            break
        time.sleep(1)
    assert attempts not in ("", "0"), "expired-lease delivery was never reclaimed"

    # Sweep events: requeue enqueues exactly one deduped sweep.failed delivery.
    st, _, idata = req("POST", "/api/v1/invoices",
                       {"chainId": 84532, "orderId": "inv-webhook-sweep", "baseAmount": "50000000"},
                       {"X-API-Key": api_key})
    assert st == 201, (st, idata)
    pid = idata["payment"]["id"]
    assert psql(f"UPDATE payments SET status='complete', received_amount='50000000' WHERE id='{pid}';").returncode == 0
    st, _, tdata = req("POST", "/api/sweeps/trigger", {"chainId": 84532}, auth)
    assert st == 200 and tdata["queued"] is True, (st, tdata)
    bid = tdata["batch"]["id"]
    assert req("POST", f"/api/sweeps/{bid}/requeue", {"reason": "webhook probe"}, auth)[0] == 200
    assert req("POST", f"/api/sweeps/{bid}/requeue", {"reason": "again"}, auth)[0] == 409  # exists but already failed (P0-2: 409, not 404)
    count = psql(
        f"SELECT count(*) FROM webhook_deliveries WHERE event_type='sweep.failed' "
        f"AND payload->>'batchId'='{bid}';"
    ).stdout.strip()
    assert count == "1", f"expected exactly one sweep.failed webhook, got {count}"
    print("[PASS] probe_webhook_config_lease_retry_dead_letter")


def main():
    try:
        probe_checkout_ui_contract()
        probe_fail_closed_without_factory()
        start_hardened_container()
        probe_non_root_scram_secret_perms()
        probe_security_headers_and_cors()
        root_token, _ = probe_setup_token_and_password_policy()
        probe_login_rate_limit()
        probe_health_minimal_unauthenticated(root_token)
        probe_auth_and_viewer_rbac(root_token)
        probe_refresh_rotation_replay_revokes_family()
        project_id, api_key = probe_ssrf_and_project_validation(root_token)
        payment_id = probe_api_key_invoice_and_non_seizing(api_key)
        probe_duplicate_order_id_conflict(api_key)
        probe_c2_failure_rollback_no_row_mutation(root_token, api_key)
        probe_reorg_ledger_and_exact_once_sweep(root_token, payment_id, api_key)
        probe_cross_project_same_order_distinct_deposit(root_token, api_key)
        probe_checkout_qr_http_and_csp(api_key)
        probe_tenant_isolation_on_sweeps(root_token)
        probe_webhook_config_lease_retry_dead_letter(root_token, project_id, api_key)
        probe_totp_password_check_and_replay_rejection(root_token)
        probe_escrow_claim_dashboard_and_calldata(root_token)
        probe_backup_restore_drill()
        probe_spa_xss_free_and_backup_sigterm()
        print("ALL SMOKE PROBES PASSED")
    finally:
        run(f"docker rm -f {CONTAINER} {FAIL_CONTAINER}", check=False)


if __name__ == "__main__":
    main()
