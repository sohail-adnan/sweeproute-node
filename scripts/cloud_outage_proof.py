#!/usr/bin/env python3
"""Cloud-outage operator proof harness (testnet only, no keys held).

Sequence: block cloud -> invoice on operator only -> pay (external wallet)
-> watcher sees it -> sweep exact split -> webhook once -> restore cloud
-> catch-up creates no duplicates -> cloud merchant routes stay 410.

This script never holds a private key and never pays. Payment is done by
the operator's own test wallet; pass its hash back via PAY_TX_HASH.
Secrets come from the environment only and are never printed.

Dry run (default): checks cloud 410 tombstones and operator health/status,
creates nothing.
Execute: --execute with CONFIRM_TESTNET=1, OPERATOR_BASE_URL,
OPERATOR_API_KEY, OPERATOR_BEARER, ORDER_ID, BASE_AMOUNT, and, after the
external payment, PAY_TX_HASH. Run it once to create the invoice and print
the deposit address, pay externally, then run again with PAY_TX_HASH to
verify watcher, sweep, webhook, and (after restoring cloud) catch-up.
"""
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

TESTNET_CHAINS = {84532, 97}  # Base Sepolia, BSC testnet
CLOUD_MERCHANT_ROUTES = [
    ("POST", "/predict"), ("POST", "/fee-preview"),
    ("POST", "/calldata/sweep"), ("POST", "/calldata/sweep-many"),
    ("POST", "/v1/invoices"), ("GET", "/v1/invoices"), ("GET", "/v1/sweeps"),
]


def chain_allowed(chain_id):
    return chain_id in TESTNET_CHAINS


def cloud_blocked(status):
    if not status:
        return False
    return status.get("mode") == "standalone" or status.get("healthy") is False


def exact_split(pay):
    try:
        total = int(pay["netAmount"]) + int(pay["platformFee"]) + int(pay["operatorFee"])
        # expectedAmount is the gross the payer owes (net + fees). A total
        # equal only to baseAmount while expected is higher is missing money.
        return total == int(pay["expectedAmount"])
    except (KeyError, TypeError, ValueError):
        return False


def exact_received(received, expected):
    try:
        return int(received) == int(expected)
    except (TypeError, ValueError):
        return False


def credential_url_allowed(url):
    """Bearer/API key must never travel over plain HTTP off-host."""
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme == "https":
        return bool(parsed.hostname)
    return parsed.scheme == "http" and parsed.hostname in {"localhost", "127.0.0.1", "::1"}


def webhook_once(deliveries, payment_id):
    hits = [d for d in deliveries if str(d.get("paymentId")) == str(payment_id)
            and d.get("status") in {"delivered", "sent", "success"}]
    return len(hits) == 1


def no_duplicates(before, after):
    return all(after.get(k, 0) == v for k, v in before.items())


def all_tombstoned(results):
    return all(results.get(route) == 410 for route in CLOUD_MERCHANT_ROUTES)


def req(base, method, path, body=None, headers=None):
    data = json.dumps(body).encode() if body is not None else None
    r = urllib.request.Request(base.rstrip("/") + path, data=data, method=method,
                               headers={"content-type": "application/json",
                                        "user-agent": "sweeproute-cloud-outage-proof/1",
                                        **(headers or {})})
    try:
        with urllib.request.urlopen(r, timeout=20) as resp:
            return resp.status, json.loads(resp.read() or b"{}")
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read() or b"{}")
        except Exception:
            return e.code, {}
    except Exception:
        return 0, {}


def check_cloud_tombstones(cloud):
    results = {}
    for method, path in CLOUD_MERCHANT_ROUTES:
        code, _ = req(cloud, method, path, {} if method == "POST" else None)
        if code == 0:  # one retry on a dropped connection, never on an answer
            code, _ = req(cloud, method, path, {} if method == "POST" else None)
        results[(method, path)] = code
        print(f"- cloud {method} {path} -> {code}")
    return results


def counts(operator, auth, payment_id):
    _, sweeps = req(operator, "GET", "/api/sweeps", headers=auth)
    _, hooks = req(operator, "GET", "/api/webhooks/deliveries", headers=auth)
    sweep_rows = sweeps if isinstance(sweeps, list) else sweeps.get("sweeps", [])
    hook_rows = hooks if isinstance(hooks, list) else hooks.get("deliveries", [])
    return ({"sweeps": len(sweep_rows), "webhooks": len(hook_rows)}, hook_rows)


def main():
    if "--self-test" in sys.argv:
        assert chain_allowed(84532) and not chain_allowed(8453)
        assert cloud_blocked({"mode": "standalone", "healthy": False})
        assert not cloud_blocked({"mode": "cloud", "healthy": True})
        assert exact_split({"baseAmount": "10", "expectedAmount": "11",
                            "netAmount": "10", "platformFee": "1", "operatorFee": "0"})
        assert not exact_split({"baseAmount": "10", "expectedAmount": "11",
                                "netAmount": "9", "platformFee": "1", "operatorFee": "0"})
        assert exact_received("11", "11") and not exact_received("12", "11")
        assert credential_url_allowed("https://operator.example")
        assert not credential_url_allowed("http://operator.example")
        assert webhook_once([{"paymentId": "a", "status": "delivered"}], "a")
        assert no_duplicates({"sweeps": 1}, {"sweeps": 1})
        assert all_tombstoned({r: 410 for r in CLOUD_MERCHANT_ROUTES})
        print("[PASS] cloud_outage_proof self-test")
        return 0

    chain_id = int(os.environ.get("CHAIN_ID", "84532"))
    if not chain_allowed(chain_id):
        print(f"BLOCKER: chain {chain_id} is not testnet; refusing")
        return 2
    cloud = os.environ.get("CLOUD_BASE_URL", "https://sweeproute-testnet.blackbyte.net")
    operator = os.environ.get("OPERATOR_BASE_URL", "")
    execute = "--execute" in sys.argv

    print("Step 1: cloud merchant routes must all be 410")
    tomb = check_cloud_tombstones(cloud)
    if not all_tombstoned(tomb):
        print("BLOCKER: cloud merchant route not 410 (see above); proof cannot pass")
        return 1
    if not operator:
        print("BLOCKER: OPERATOR_BASE_URL not set; test2 operator proof is the dependency")
        return 1 if execute else 0

    if not credential_url_allowed(operator):
        print("BLOCKER: OPERATOR_BASE_URL must be https (http only for localhost); refusing to send credentials")
        return 2
    auth = {"Authorization": f"Bearer {os.environ.get('OPERATOR_BEARER', '')}"}
    code, health = req(operator, "GET", "/health")
    print(f"Step 2: operator health -> {code}")
    code, status = req(operator, "GET", "/api/cloud/status", headers=auth)
    print(f"Step 3: cloud blocked on operator -> mode={status.get('mode')} healthy={status.get('healthy')}")
    if not cloud_blocked(status):
        print("BLOCKER: cloud not blocked; restart operator with "
              "SWEEPROUTE_DISABLED_MODULES=config-sync or block cloud egress, then rerun")
        return 1
    if not execute:
        print("Dry run only. Nothing created. Sequence ready for --execute after test2 proof.")
        return 0
    if os.environ.get("CONFIRM_TESTNET") != "1":
        print("BLOCKER: set CONFIRM_TESTNET=1 to execute on testnet")
        return 2

    print("Step 4: create invoice on operator only")
    code, data = req(operator, "POST", "/api/v1/invoices",
                     {"chainId": chain_id, "orderId": os.environ["ORDER_ID"],
                      "baseAmount": os.environ["BASE_AMOUNT"], "expiresMinutes": 120},
                     {"X-API-Key": os.environ["OPERATOR_API_KEY"]})
    pay = data.get("payment", {})
    if code not in (200, 201) or not pay.get("depositAddress"):
        print(f"BLOCKER: invoice create -> {code}")
        return 1
    print(f"- invoice {pay.get('id')} deposit {pay['depositAddress']} "
          f"expected {pay.get('expectedAmount')} exact_split={exact_split(pay)}")
    if not exact_split(pay):
        print("BLOCKER: split does not add up exactly")
        return 1
    if not os.environ.get("PAY_TX_HASH"):
        print("Next: pay exact expected amount from the test wallet to the deposit "
              "address, then rerun with PAY_TX_HASH set. Script holds no key.")
        return 0

    print("Step 5: watcher must see the payment")
    deadline = time.time() + int(os.environ.get("WATCH_TIMEOUT_SECS", "600"))
    while time.time() < deadline:
        _, rows = req(operator, "GET", "/api/payments", headers=auth)
        rows = rows if isinstance(rows, list) else rows.get("payments", [])
        mine = [r for r in rows if str(r.get("id")) == str(pay["id"])]
        if mine and exact_received(mine[0].get("receivedAmount", 0), pay["expectedAmount"]):
            pay = mine[0]
            break
        time.sleep(15)
    else:
        print("BLOCKER: watcher did not see the exact payment amount in time (overpay also fails)")
        return 1
    print(f"- watcher received {pay.get('receivedAmount')} status {pay.get('status')}")

    print("Step 6: trigger sweep once, second trigger must queue nothing new")
    req(operator, "POST", "/api/sweeps/trigger", {"chainId": chain_id}, auth)
    time.sleep(10)
    before, hooks = counts(operator, auth, pay["id"])
    code, again = req(operator, "POST", "/api/sweeps/trigger", {"chainId": chain_id}, auth)
    print(f"- counts {before}; repeat trigger queued={again.get('queued')}")
    if again.get("queued"):
        print("BLOCKER: repeat sweep trigger queued a new batch (duplicate sweep risk)")
        return 1
    if not webhook_once(hooks, pay["id"]):
        print("BLOCKER: webhook not exactly once yet; check deliveries and rerun verify")
        return 1
    print("- webhook exactly once")

    print("Step 7: restore cloud, wait for catch-up, counts must not grow")
    print("Restore config-sync / cloud egress now, then press Enter.")
    input()
    time.sleep(int(os.environ.get("CATCHUP_WAIT_SECS", "120")))
    after, _ = counts(operator, auth, pay["id"])
    if not no_duplicates(before, after):
        print(f"BLOCKER: duplicates after catch-up {before} -> {after}")
        return 1
    print(f"- catch-up clean {before} -> {after}")
    print("PROOF PASS: cloud-outage operator sequence complete on testnet")
    return 0


if __name__ == "__main__":
    sys.exit(main())
