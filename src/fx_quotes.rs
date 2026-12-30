//! FX quotes (feature `fiat`, off by default): a provider
//! trait, the European Central Bank daily feed adapter and
//! the Frankfurter adapter.
//!
//! Rules from the library report, enforced by the types:
//! - Rates are parsed into `rust_decimal::Decimal` directly
//!   from the provider's decimal text. No rate ever passes
//!   through an `f64` arithmetic operation.
//! - Every stored rate carries `(provider, rate_date,
//!   fetched_at)` as three separate facts. `rate_date` is the
//!   date the PROVIDER assigns to the rate, read from the
//!   payload; `fetched_at` is when this node fetched it. A
//!   fetch time is never presented as a rate time.
//! - The stored rate's reference (`provider:rate_date:BASE/QUOTE`)
//!   is what invoice and confirmation records name, so a fiat
//!   fee pull is computed at the stored rate, never a live one.
//! - Both providers here are free and keyless. No keyed
//!   provider, no signup: keyed candidates from the library
//!   report (exchangerate.host, Open Exchange Rates,
//!   ExchangeRate-API) are deliberately not implemented.
//!
//! ECB attribution: the daily reference rates are published
//! by the European Central Bank for free reuse with
//! attribution. This module records that attribution in
//! [`ECB_ATTRIBUTION`] and the operator API exposes it.

use std::collections::HashMap;
use std::str::FromStr;

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use rust_decimal::Decimal;

/// Attribution recorded for the ECB feed, in code and in the
/// operator API.
pub const ECB_ATTRIBUTION: &str = "Reference rates published by the European Central Bank (euro foreign exchange reference rates, daily feed). The ECB reference rates are for information purposes; they are not transaction rates.";

/// Attribution for the Frankfurter adapter (it republishes
/// ECB data; keyless and self-hostable).
pub const FRANKFURTER_ATTRIBUTION: &str = "Rates served by the Frankfurter API (frankfurter.app), which republishes European Central Bank reference data.";

/// One stored FX rate: a single provider fact with its three
/// time/provider coordinates kept separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FxRate {
    /// Provider wire name (`ecb` or `frankfurter`).
    pub provider: String,
    /// Base currency the rate is quoted against.
    pub base_currency: String,
    /// Quote currency.
    pub quote_currency: String,
    /// The rate, parsed from the provider's decimal text.
    pub rate: Decimal,
    /// The date the provider assigns to this rate
    /// (`YYYY-MM-DD`), from the payload — never the fetch time.
    pub rate_date: String,
    /// Unix time this node fetched the rate.
    pub fetched_at_unix: i64,
}

impl FxRate {
    /// The stored-rate reference named by invoice and
    /// confirmation records: `provider:rate_date:BASE/QUOTE`.
    #[must_use]
    pub fn rate_ref(&self) -> String {
        format!(
            "{}:{}:{}/{}",
            self.provider, self.rate_date, self.base_currency, self.quote_currency
        )
    }
}

/// Why an FX operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FxError {
    /// Provider payload did not match the expected shape.
    Parse(String),
    /// HTTP fetch failed (status carried, body never echoed).
    Fetch(String),
    /// Currency code malformed.
    InvalidCurrency(String),
}

impl std::fmt::Display for FxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(why) => write!(f, "fx payload parse failed: {why}"),
            Self::Fetch(why) => write!(f, "fx fetch failed: {why}"),
            Self::InvalidCurrency(code) => write!(f, "invalid currency code: {code}"),
        }
    }
}

impl std::error::Error for FxError {}

fn check_currency(code: &str) -> Result<String, FxError> {
    let code = code.trim().to_ascii_uppercase();
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(code)
    } else {
        Err(FxError::InvalidCurrency(code))
    }
}

fn parse_decimal(text: &str) -> Result<Decimal, FxError> {
    Decimal::from_str(text.trim()).map_err(|e| FxError::Parse(format!("bad decimal {text:?}: {e}")))
}

/// A source of daily FX reference rates. Implementations are
/// keyless: a provider that needs an API key or a signup does
/// not belong behind this trait in this packet.
pub trait FxQuoteProvider: Send + Sync {
    /// Stable provider wire name, used in stored references.
    fn name(&self) -> &'static str;
    /// Attribution text the API must expose for this provider.
    fn attribution(&self) -> &'static str;
    /// The keyless daily-feed URL for a base currency.
    ///
    /// # Errors
    /// Returns [`FxError::InvalidCurrency`] for a bad code.
    fn url(&self, base: &str) -> Result<String, FxError>;
    /// Parse a fetched payload into rates. `fetched_at_unix`
    /// is supplied by the caller (the fetch clock); the rate
    /// date must come from the payload itself.
    ///
    /// # Errors
    /// Returns [`FxError::Parse`] for a malformed payload.
    fn parse(&self, body: &str, fetched_at_unix: i64) -> Result<Vec<FxRate>, FxError>;
}

/// European Central Bank daily reference feed adapter.
/// The feed is EUR-based by construction; asking for another
/// base is refused rather than silently repriced.
#[derive(Debug, Default, Clone, Copy)]
pub struct EcbProvider;

impl FxQuoteProvider for EcbProvider {
    fn name(&self) -> &'static str {
        "ecb"
    }

    fn attribution(&self) -> &'static str {
        ECB_ATTRIBUTION
    }

    fn url(&self, base: &str) -> Result<String, FxError> {
        if check_currency(base)? != "EUR" {
            return Err(FxError::Parse(
                "the ECB daily feed is EUR-based; other bases are not repriced here".to_string(),
            ));
        }
        Ok("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml".to_string())
    }

    fn parse(&self, body: &str, fetched_at_unix: i64) -> Result<Vec<FxRate>, FxError> {
        let mut reader = Reader::from_str(body);
        let mut date: Option<String> = None;
        let mut rates = Vec::new();

        loop {
            match reader.read_event() {
                Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"Cube" => {
                    let mut currency: Option<String> = None;
                    let mut rate_text: Option<String> = None;

                    for attr_res in e.attributes() {
                        let attr = attr_res.map_err(|err| FxError::Parse(err.to_string()))?;
                        let value = attr
                            .normalized_value(XmlVersion::Explicit1_0)
                            .map_err(|err| FxError::Parse(err.to_string()))?;
                        match attr.key.as_ref() {
                            b"time" if date.is_none() => date = Some(value.into_owned()),
                            b"currency" => currency = Some(value.into_owned()),
                            b"rate" => rate_text = Some(value.into_owned()),
                            _ => {}
                        }
                    }

                    if let Some(raw_currency) = currency {
                        let quote_currency = check_currency(&raw_currency)?;
                        let raw_rate = rate_text
                            .ok_or_else(|| FxError::Parse("attribute rate missing".to_string()))?;
                        let rate_date = date
                            .clone()
                            .ok_or_else(|| FxError::Parse("attribute time missing".to_string()))?;
                        rates.push(FxRate {
                            provider: self.name().to_string(),
                            base_currency: "EUR".to_string(),
                            quote_currency,
                            rate: parse_decimal(&raw_rate)?,
                            rate_date,
                            fetched_at_unix,
                        });
                    }
                }
                Ok(Event::Eof) => break,
                Err(err) => return Err(FxError::Parse(err.to_string())),
                _ => {}
            }
        }

        if date.is_none() {
            return Err(FxError::Parse("attribute time missing".to_string()));
        }
        if rates.is_empty() {
            return Err(FxError::Parse(
                "no currency cubes in ECB payload".to_string(),
            ));
        }
        Ok(rates)
    }
}

/// Frankfurter adapter: keyless JSON API republishing ECB
/// reference data (also self-hostable, which is why it is the
/// second adapter).
#[derive(Debug, Default, Clone, Copy)]
pub struct FrankfurterProvider;

impl FxQuoteProvider for FrankfurterProvider {
    fn name(&self) -> &'static str {
        "frankfurter"
    }

    fn attribution(&self) -> &'static str {
        FRANKFURTER_ATTRIBUTION
    }

    fn url(&self, base: &str) -> Result<String, FxError> {
        let base = check_currency(base)?;
        Ok(format!("https://api.frankfurter.app/latest?from={base}"))
    }

    fn parse(&self, body: &str, fetched_at_unix: i64) -> Result<Vec<FxRate>, FxError> {
        let value: serde_json::Value =
            serde_json::from_str(body).map_err(|e| FxError::Parse(e.to_string()))?;
        let base = check_currency(
            value
                .get("base")
                .and_then(|v| v.as_str())
                .ok_or_else(|| FxError::Parse("missing base".to_string()))?,
        )?;
        // The rate date is the payload's own `date` field.
        let date = value
            .get("date")
            .and_then(|v| v.as_str())
            .ok_or_else(|| FxError::Parse("missing date".to_string()))?
            .to_string();
        let rates_obj = value
            .get("rates")
            .and_then(|v| v.as_object())
            .ok_or_else(|| FxError::Parse("missing rates object".to_string()))?;
        let mut rates = Vec::new();
        for (currency, number) in rates_obj {
            // serde_json::Number's Display is the shortest
            // round-trip decimal text; the Decimal is built
            // from that text, never from an f64 operation.
            rates.push(FxRate {
                provider: self.name().to_string(),
                base_currency: base.clone(),
                quote_currency: check_currency(currency)?,
                rate: parse_decimal(&number.to_string())?,
                rate_date: date.clone(),
                fetched_at_unix,
            });
        }
        if rates.is_empty() {
            return Err(FxError::Parse("empty rates object".to_string()));
        }
        Ok(rates)
    }
}

/// Fetch and parse one provider's daily rates. The fetch clock
/// is `OffsetDateTime::now_utc`; the rate date still comes
/// from the payload inside `parse`.
///
/// # Errors
/// Returns [`FxError`] for a bad base, a non-success HTTP
/// status, or a malformed payload.
pub async fn fetch_rates(
    client: &reqwest::Client,
    provider: &dyn FxQuoteProvider,
    base: &str,
) -> Result<Vec<FxRate>, FxError> {
    let url = provider.url(base)?;
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| FxError::Fetch(e.without_url().to_string()))?;
    if !response.status().is_success() {
        return Err(FxError::Fetch(format!(
            "provider returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let body = response
        .text()
        .await
        .map_err(|e| FxError::Fetch(e.without_url().to_string()))?;
    provider.parse(&body, time::OffsetDateTime::now_utc().unix_timestamp())
}

/// Look a provider up by wire name.
///
/// # Errors
/// Returns [`FxError::Parse`] for an unknown provider name.
pub fn provider_by_name(name: &str) -> Result<Box<dyn FxQuoteProvider>, FxError> {
    match name {
        "ecb" => Ok(Box::new(EcbProvider)),
        "frankfurter" => Ok(Box::new(FrankfurterProvider)),
        _ => Err(FxError::Parse(format!("unknown fx provider: {name}"))),
    }
}

/// Stored rates, keyed by their stored-rate reference. This
/// is the store invoice and confirmation records point at:
/// a fee pull reads the rate from here by reference, so the
/// rate used is the rate that was stored, provably.
#[derive(Debug, Default)]
pub struct FxStore {
    rates: HashMap<String, FxRate>,
}

impl FxStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Store a fetched batch; returns the stored references.
    pub fn store(&mut self, rates: Vec<FxRate>) -> Vec<String> {
        let mut refs = Vec::new();
        for rate in rates {
            refs.push(rate.rate_ref());
            self.rates.insert(rate.rate_ref(), rate);
        }
        refs
    }

    /// Read a stored rate by its reference.
    #[must_use]
    pub fn get(&self, rate_ref: &str) -> Option<&FxRate> {
        self.rates.get(rate_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECB_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gesmes:Envelope xmlns:gesmes="http://www.gesmes.org/xml/2002-08-01" xmlns="http://www.ecb.int/vocabulary/2002-08-01/eurofxref">
<gesmes:subject>Reference rates</gesmes:subject>
<Cube><Cube time='2026-07-14'><Cube currency='USD' rate='1.0842'/><Cube currency='GBP' rate='0.8546'/><Cube currency='AED' rate='3.9815'/></Cube></Cube>
</gesmes:Envelope>"#;

    const ECB_REALISTIC_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gesmes:Envelope xmlns:gesmes="http://www.gesmes.org/xml/2002-08-01" xmlns="http://www.ecb.int/vocabulary/2002-08-01/eurofxref">
	<gesmes:subject>Reference rates</gesmes:subject>
	<gesmes:Sender>
		<gesmes:name>European Central Bank</gesmes:name>
	</gesmes:Sender>
	<Cube>
		<Cube time='2026-07-14'>
			<Cube currency='USD' rate='1.0842'/>
			<Cube currency='JPY' rate='172.55'/>
			<Cube currency='GBP' rate='0.8546'/>
			<Cube currency='CHF' rate='0.9618'/>
			<Cube currency='AED' rate='3.9815'/>
		</Cube>
	</Cube>
</gesmes:Envelope>"#;

    const FRANKFURTER_JSON: &str =
        r#"{"amount":1.0,"base":"EUR","date":"2026-07-14","rates":{"USD":1.0842,"AED":3.9815}}"#;

    #[test]
    fn ecb_parse_realistic_document_and_error_cases() {
        let rates = EcbProvider
            .parse(ECB_REALISTIC_XML, 1_784_000_000)
            .expect("realistic ECB XML should parse");
        assert_eq!(rates.len(), 5);
        let expected = [
            ("USD", "1.0842"),
            ("JPY", "172.55"),
            ("GBP", "0.8546"),
            ("CHF", "0.9618"),
            ("AED", "3.9815"),
        ];
        for (currency, rate_str) in expected {
            let entry = rates
                .iter()
                .find(|r| r.quote_currency == currency)
                .expect("expected currency present");
            assert_eq!(entry.provider, "ecb");
            assert_eq!(entry.base_currency, "EUR");
            assert_eq!(entry.rate.to_string(), rate_str);
            assert_eq!(entry.rate_date, "2026-07-14");
            assert_eq!(entry.fetched_at_unix, 1_784_000_000);
        }

        // Malformed / incomplete inputs must fail with Parse or InvalidCurrency.
        assert!(matches!(
            EcbProvider.parse("<Cube><Cube currency='USD' rate='1.0'/></Cube>", 0),
            Err(FxError::Parse(_))
        ));
        assert!(matches!(
            EcbProvider.parse("<Cube><Cube time='2026-07-14'></Cube></Cube>", 0),
            Err(FxError::Parse(_))
        ));
        assert!(matches!(
            EcbProvider.parse(
                "<Cube><Cube time='2026-07-14'><Cube currency='USD' rate='not-a-num'/></Cube></Cube>",
                0
            ),
            Err(FxError::Parse(_))
        ));
        assert!(matches!(
            EcbProvider.parse(
                "<Cube><Cube time='2026-07-14'><Cube currency='US' rate='1.0'/></Cube></Cube>",
                0
            ),
            Err(FxError::InvalidCurrency(_))
        ));
        assert!(matches!(
            EcbProvider.parse("<Cube><Cube time='2026-07-14'><Cube currency='USD'", 0),
            Err(FxError::Parse(_))
        ));
    }

    #[test]
    fn ecb_parse_keeps_rate_date_and_fetch_time_separate() {
        let rates = EcbProvider.parse(ECB_XML, 1_999_999_999).expect("parse");
        assert_eq!(rates.len(), 3);
        let usd = rates
            .iter()
            .find(|r| r.quote_currency == "USD")
            .expect("usd");
        assert_eq!(usd.rate.to_string(), "1.0842");
        assert_eq!(usd.rate_date, "2026-07-14");
        assert_eq!(usd.fetched_at_unix, 1_999_999_999);
        assert_eq!(usd.rate_ref(), "ecb:2026-07-14:EUR/USD");
        assert!(EcbProvider.url("USD").is_err());
        assert!(EcbProvider.url("EUR").is_ok());
    }

    #[test]
    fn frankfurter_parse_uses_payload_date_and_exact_decimal() {
        let rates = FrankfurterProvider
            .parse(FRANKFURTER_JSON, 42)
            .expect("parse");
        let aed = rates
            .iter()
            .find(|r| r.quote_currency == "AED")
            .expect("aed");
        assert_eq!(aed.rate.to_string(), "3.9815");
        assert_eq!(aed.rate_date, "2026-07-14");
        assert_eq!(aed.fetched_at_unix, 42);
        assert_eq!(aed.rate_ref(), "frankfurter:2026-07-14:EUR/AED");
        assert!(FrankfurterProvider.parse("not json", 0).is_err());
        assert!(provider_by_name("exchangerate.host").is_err());
    }

    #[test]
    fn store_round_trips_by_reference() {
        let mut store = FxStore::new();
        let rates = EcbProvider.parse(ECB_XML, 7).expect("parse");
        let refs = store.store(rates);
        assert!(refs.contains(&"ecb:2026-07-14:EUR/USD".to_string()));
        let stored = store.get("ecb:2026-07-14:EUR/USD").expect("stored");
        assert_eq!(stored.rate.to_string(), "1.0842");
        assert!(store.get("ecb:2026-07-14:EUR/JPY").is_none());
    }
}
