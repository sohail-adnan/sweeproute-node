"""Failing-first tests for the cloud-outage proof harness pure logic."""
import cloud_outage_proof as p


def test_mainnet_refused_testnet_allowed():
    assert p.chain_allowed(84532) and p.chain_allowed(97)
    assert not p.chain_allowed(8453) and not p.chain_allowed(56)


def test_cloud_blocked_only_when_standalone_or_unhealthy():
    assert p.cloud_blocked({"mode": "standalone", "healthy": False})
    assert p.cloud_blocked({"mode": "cloud", "healthy": False})
    assert not p.cloud_blocked({"mode": "cloud", "healthy": True})
    assert not p.cloud_blocked({})


def test_exact_split():
    pay = {"baseAmount": "50000000", "expectedAmount": "51000000",
           "netAmount": "50000000", "platformFee": "600000", "operatorFee": "400000"}
    assert p.exact_split(pay)
    pay["operatorFee"] = "400001"
    assert not p.exact_split(pay)


def test_webhook_once_and_catchup_no_duplicates():
    deliveries = [{"paymentId": "a", "status": "delivered"}]
    assert p.webhook_once(deliveries, "a")
    assert not p.webhook_once(deliveries + deliveries, "a")
    before = {"sweeps": 1, "webhooks": 1, "payments": 1}
    assert p.no_duplicates(before, dict(before))
    assert not p.no_duplicates(before, {"sweeps": 2, "webhooks": 1, "payments": 1})


def test_cloud_merchant_tombstones_all_410():
    results = {(m, path): 410 for m, path in p.CLOUD_MERCHANT_ROUTES}
    assert p.all_tombstoned(results)
    results[("GET", "/v1/invoices")] = 401
    assert not p.all_tombstoned(results)




def test_exact_split_total_must_equal_expected_not_base():
    # net+fees == base but payer owes expected (gross): missing money.
    pay = {"baseAmount": "50000000", "expectedAmount": "51000000",
           "netAmount": "49000000", "platformFee": "600000", "operatorFee": "400000"}
    assert not p.exact_split(pay)


def test_exact_received_rejects_overpay():
    assert p.exact_received("51000000", "51000000")
    assert not p.exact_received("51000001", "51000000")
    assert not p.exact_received("50999999", "51000000")


def test_operator_url_never_sends_bearer_over_plain_http():
    assert p.credential_url_allowed("https://operator.example")
    assert p.credential_url_allowed("http://127.0.0.1:8080")
    assert p.credential_url_allowed("http://localhost:8080")
    assert not p.credential_url_allowed("http://operator.example")
    assert not p.credential_url_allowed("ftp://operator.example")


if __name__ == "__main__":
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            fn()
            print(f"[PASS] {name}")
