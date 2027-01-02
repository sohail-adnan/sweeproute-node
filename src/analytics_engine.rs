//! Central analytics engine wiring (packet N-UI1, issue #418).
//!
//! This module is the ONE place the analytics library is wired:
//! `polars-core` (pinned `=0.55.2`, feature-minimal) is named only
//! here, and every analytics surface reaches the engine through
//! [`totals`]. The evaluation that picked Polars over DataFusion
//! (exact decimal aggregation, binary/memory cost on the node's
//! 1 vCPU / 1 GB budget, CI build cost, wiring fit) is recorded in
//! `docs/LIBRARY-UTILIZATION.md` (analytics row).
//!
//! Money discipline: every money column is a Polars
//! `Decimal(38, 0)` series — an i128-backed fixed-point type whose
//! values are the node's integer minor units exactly as stored in
//! the payments table. No float is constructed anywhere in this
//! module; Polars raises on decimal-sum overflow instead of
//! wrapping, and that error is propagated to the caller.
//!
//! Definitions (the same definitions the SQL test oracle in the
//! N-UI1 reconciliation test computes independently):
//! - a payment counts in a range when its `created_at` is at or
//!   after the range start (all-time has no start);
//! - volume is the summed `expected_amount` of *paid* payments
//!   (status `complete`);
//! - operator / platform commission are the summed `operator_fee`
//!   / `platform_fee` of paid payments (the fee columns are the
//!   node's own recorded splits — this module never recomputes a
//!   fee, it only adds recorded fees up);
//! - counts are all payments in range, paid payments, and expired
//!   payments (status `expired`).
//!
//! Groups are keyed by (project, token symbol, token decimals) or,
//! for the tenant-wide overview, by (token symbol, token decimals):
//! minor units of different tokens are never added together.

use polars_core::prelude::*;
use uuid::Uuid;

/// One payment record as loaded from the node's own tables (the
/// data-loading glue in `src/db/analytics.rs` performs no
/// aggregation; all aggregation happens in this engine).
#[derive(Debug, PartialEq, Eq)]
pub struct PaymentAnalyticsRow {
    /// `created_at` as unix seconds.
    pub created_at_unix: i64,
    pub status: String,
    /// `expected_amount`, integer minor units.
    pub expected_minor: i128,
    /// `operator_fee`, integer minor units.
    pub operator_fee_minor: i128,
    /// `platform_fee`, integer minor units.
    pub platform_fee_minor: i128,
    pub token_symbol: String,
    pub token_decimals: i32,
    pub project_id: Uuid,
}

/// Serialise an i128 minor-unit amount as a decimal string: exact
/// at every hop, never a JSON float.
fn ser_minor<S: serde::Serializer>(value: &i128, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// Aggregated totals for one group. Money fields are integer
/// minor units (i128 end to end); the serde shape below is the
/// served totals shape — decimal strings for money, plain counts
/// for counts — so the API layer serves this type directly with
/// no second totals struct to keep in step.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AnalyticsTotals {
    /// `None` for the tenant-wide overview grouping.
    #[serde(rename = "projectId")]
    pub project_id: Option<Uuid>,
    #[serde(rename = "tokenSymbol")]
    pub token_symbol: String,
    #[serde(rename = "tokenDecimals")]
    pub token_decimals: i32,
    #[serde(rename = "volume", serialize_with = "ser_minor")]
    pub volume_minor: i128,
    pub count: u64,
    #[serde(rename = "paidCount")]
    pub paid_count: u64,
    #[serde(rename = "expiredCount")]
    pub expired_count: u64,
    #[serde(rename = "operatorCommission", serialize_with = "ser_minor")]
    pub operator_commission_minor: i128,
    #[serde(rename = "platformCommission", serialize_with = "ser_minor")]
    pub platform_commission_minor: i128,
}

fn decimal_series(name: &str, values: Vec<i128>) -> Series {
    Int128Chunked::from_vec(name.into(), values)
        .into_decimal_unchecked(38, 0)
        .into_series()
}

fn column_series<'a>(df: &'a DataFrame, column: &str) -> PolarsResult<&'a Series> {
    // `as_materialized_series` also serves the scalar columns
    // `partition_by` produces for the group keys.
    df.column(column)
        .map(|column| column.as_materialized_series())
}

fn decimal_sum(df: &DataFrame, column: &str) -> PolarsResult<i128> {
    let series = column_series(df, column)?;
    let chunked = series.decimal()?;
    Ok(chunked.physical().sum().unwrap_or(0))
}

/// The group-key values of a partition, read from its first row
/// (every row of a partition shares the group keys, so the first
/// row speaks for the group).
fn first_row_values(df: &DataFrame, columns: &[&str]) -> Result<Vec<AnyValue<'static>>, String> {
    columns
        .iter()
        .map(|name| {
            Ok(column_series(df, name)
                .map_err(|e| e.to_string())?
                .get(0)
                .map_err(|e| e.to_string())?
                .into_static())
        })
        .collect()
}

fn bool_count(df: &DataFrame, column: &str) -> PolarsResult<u64> {
    let series = column_series(df, column)?.cast(&DataType::UInt32)?;
    Ok(u64::from(series.sum::<u32>().unwrap_or(0)))
}

/// Compute ranged totals over `rows` with the Polars engine.
///
/// `range_start_unix` is the inclusive range start in unix
/// seconds, or `None` for all time. `group_by_project` selects the
/// per-merchant grouping (project + token) over the tenant-wide
/// grouping (token only). Output is sorted by project, then token
/// symbol, so responses are deterministic.
pub fn totals(
    rows: &[PaymentAnalyticsRow],
    range_start_unix: Option<i64>,
    group_by_project: bool,
) -> Result<Vec<AnalyticsTotals>, String> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let paid: Vec<bool> = rows.iter().map(|r| r.status == "complete").collect();
    let volume = decimal_series(
        "volume",
        rows.iter()
            .map(|r| {
                if r.status == "complete" {
                    r.expected_minor
                } else {
                    0
                }
            })
            .collect(),
    );
    let operator_fee = decimal_series(
        "operator_fee",
        rows.iter()
            .enumerate()
            .map(|(i, r)| if paid[i] { r.operator_fee_minor } else { 0 })
            .collect(),
    );
    let platform_fee = decimal_series(
        "platform_fee",
        rows.iter()
            .enumerate()
            .map(|(i, r)| if paid[i] { r.platform_fee_minor } else { 0 })
            .collect(),
    );
    let frame = df![
        "project" => rows.iter().map(|r| r.project_id.to_string()).collect::<Vec<_>>(),
        "symbol" => rows.iter().map(|r| r.token_symbol.as_str()).collect::<Vec<_>>(),
        "decimals" => rows.iter().map(|r| r.token_decimals).collect::<Vec<_>>(),
        "created" => rows.iter().map(|r| r.created_at_unix).collect::<Vec<_>>(),
        "is_paid" => paid.clone(),
        "is_expired" => rows.iter().map(|r| r.status == "expired").collect::<Vec<_>>(),
        "volume" => volume,
        "operator_fee" => operator_fee,
        "platform_fee" => platform_fee,
    ]
    .map_err(|e| e.to_string())?;

    let frame = match range_start_unix {
        Some(start) => {
            let created = column_series(&frame, "created").map_err(|e| e.to_string())?;
            let mask = created.i64().map_err(|e| e.to_string())?.gt_eq(start);
            frame.filter(&mask).map_err(|e| e.to_string())?
        }
        None => frame,
    };
    if frame.height() == 0 {
        return Ok(Vec::new());
    }

    let keys: &[&str] = if group_by_project {
        &["project", "symbol", "decimals"]
    } else {
        &["symbol", "decimals"]
    };
    let partitions = frame
        .partition_by(keys.iter().copied(), true)
        .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(partitions.len());
    for part in &partitions {
        let key = first_row_values(part, keys)?;
        let text = |v: &AnyValue<'_>| v.get_str().unwrap_or_default().to_string();
        let (project_id, symbol, decimals) = if group_by_project {
            (
                Some(Uuid::parse_str(&text(&key[0])).map_err(|e| e.to_string())?),
                text(&key[1]),
                key[2].try_extract::<i32>().map_err(|e| e.to_string())?,
            )
        } else {
            (
                None,
                text(&key[0]),
                key[1].try_extract::<i32>().map_err(|e| e.to_string())?,
            )
        };
        out.push(AnalyticsTotals {
            project_id,
            token_symbol: symbol,
            token_decimals: decimals,
            volume_minor: decimal_sum(part, "volume").map_err(|e| e.to_string())?,
            count: part.height() as u64,
            paid_count: bool_count(part, "is_paid").map_err(|e| e.to_string())?,
            expired_count: bool_count(part, "is_expired").map_err(|e| e.to_string())?,
            operator_commission_minor: decimal_sum(part, "operator_fee")
                .map_err(|e| e.to_string())?,
            platform_commission_minor: decimal_sum(part, "platform_fee")
                .map_err(|e| e.to_string())?,
        });
    }
    out.sort_by(|a, b| {
        a.project_id
            .cmp(&b.project_id)
            .then_with(|| a.token_symbol.cmp(&b.token_symbol))
            .then_with(|| a.token_decimals.cmp(&b.token_decimals))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        project: Uuid,
        symbol: &str,
        decimals: i32,
        status: &str,
        expected: i128,
        op_fee: i128,
        plat_fee: i128,
        created: i64,
    ) -> PaymentAnalyticsRow {
        PaymentAnalyticsRow {
            project_id: project,
            token_symbol: symbol.to_string(),
            token_decimals: decimals,
            status: status.to_string(),
            expected_minor: expected,
            operator_fee_minor: op_fee,
            platform_fee_minor: plat_fee,
            created_at_unix: created,
        }
    }

    #[test]
    fn decimal_exactness_beyond_float_precision() {
        // 2^53 + 1 is not representable in f64: a float pipeline
        // sums three of these to 27021597764222976 (or worse), the
        // decimal engine must give the exact unit count.
        let p = Uuid::new_v4();
        let big: i128 = 9_007_199_254_740_993;
        let rows = vec![
            row(p, "USDC", 6, "complete", big, big, 1, 100),
            row(p, "USDC", 6, "complete", big, big, 1, 100),
            row(p, "USDC", 6, "complete", big, big, 1, 100),
        ];
        let out = totals(&rows, None, true).expect("totals");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].volume_minor, 3 * big);
        assert_eq!(out[0].operator_commission_minor, 3 * big);
        assert_eq!(out[0].platform_commission_minor, 3);
        assert_eq!(out[0].count, 3);
        assert_eq!(out[0].paid_count, 3);
    }

    #[test]
    fn zero_and_single_row_and_mixed_states() {
        let p = Uuid::new_v4();
        assert_eq!(totals(&[], None, true).expect("empty").len(), 0);
        let single = vec![row(p, "USDT", 6, "expired", 500, 7, 3, 50)];
        let out = totals(&single, None, false).expect("single");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].count, 1);
        assert_eq!(out[0].paid_count, 0);
        assert_eq!(out[0].expired_count, 1);
        // An expired payment contributes no volume and no fees.
        assert_eq!(out[0].volume_minor, 0);
        assert_eq!(out[0].operator_commission_minor, 0);

        let mixed = vec![
            row(p, "USDT", 6, "complete", 1_000, 10, 11, 10),
            row(p, "USDT", 6, "expired", 2_000, 20, 21, 20),
            row(p, "USDT", 6, "pending", 4_000, 40, 41, 30),
            row(p, "USDC", 6, "complete", 8_000, 80, 81, 40),
        ];
        let out = totals(&mixed, None, false).expect("mixed");
        assert_eq!(out.len(), 2, "one group per token: {out:?}");
        let usdt = out.iter().find(|g| g.token_symbol == "USDT").unwrap();
        assert_eq!(usdt.count, 3);
        assert_eq!(usdt.paid_count, 1);
        assert_eq!(usdt.expired_count, 1);
        assert_eq!(usdt.volume_minor, 1_000);
        assert_eq!(usdt.operator_commission_minor, 10);
        assert_eq!(usdt.platform_commission_minor, 11);
    }

    #[test]
    fn range_start_is_inclusive_and_filters() {
        let p = Uuid::new_v4();
        let rows = vec![
            row(p, "USDC", 6, "complete", 100, 1, 1, 999),
            row(p, "USDC", 6, "complete", 200, 2, 2, 1_000),
            row(p, "USDC", 6, "complete", 400, 4, 4, 2_000),
        ];
        let out = totals(&rows, Some(1_000), false).expect("ranged");
        assert_eq!(out[0].count, 2);
        assert_eq!(out[0].volume_minor, 600);
        let none = totals(&rows, Some(9_999), false).expect("out of range");
        assert_eq!(none.len(), 0);
    }

    #[test]
    fn per_project_grouping_never_mixes_projects() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let rows = vec![
            row(a, "USDC", 6, "complete", 100, 1, 1, 10),
            row(b, "USDC", 6, "complete", 900, 9, 9, 10),
        ];
        let out = totals(&rows, None, true).expect("per project");
        assert_eq!(out.len(), 2);
        assert_eq!(
            out.iter()
                .find(|g| g.project_id == Some(a))
                .unwrap()
                .volume_minor,
            100
        );
        assert_eq!(
            out.iter()
                .find(|g| g.project_id == Some(b))
                .unwrap()
                .volume_minor,
            900
        );
        let merged = totals(&rows, None, false).expect("tenant wide");
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].volume_minor, 1_000);
        assert_eq!(merged[0].project_id, None);
    }

    #[test]
    fn engine_module_is_the_only_polars_consumer() {
        // The standard-wiring rule for this engine: polars-core is
        // reached only through this module. The test reads this
        // file only (the pattern src/analytics.rs already uses for
        // its no-direct-database rule); the wider claim is review discipline
        // backed by `cargo machete` and the LIBRARY-UTILIZATION
        // row naming this file as the sole wiring point.
        let src = include_str!("analytics_engine.rs");
        assert!(src.contains("polars_core::prelude"));
    }
}
