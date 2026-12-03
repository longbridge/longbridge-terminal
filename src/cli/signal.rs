use anyhow::Result;
use longbridge::signal::{
    SecurityFact, SecurityFactsOptions, Signal, SignalsOptions, SignalsResponse,
};

use super::{
    output::{parse_datetime_end, parse_datetime_start, print_table},
    OutputFormat,
};
use crate::utils::{datetime::fmt_rfc3339, text::truncate_width};

/// Width the signal title is trimmed to in the table view, so a row stays on
/// one terminal line next to the other columns.
const TITLE_WIDTH: usize = 60;

/// The error for a signal command the account may not use: strategy signals
/// are not offered to Longbridge Hong Kong accounts, on any route. The wording
/// stays neutral, since the account is inferred from the token.
pub(crate) fn signals_unavailable(command: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "`longbridge {command}` is not available for this account. \
         There is no equivalent; do not retry."
    )
}

/// Refuse `command` before any request when the decision says the account is
/// a Longbridge Hong Kong one; see [`crate::auth::is_hong_kong_token`].
pub(crate) fn ensure_signals_allowed(command: &str, is_hong_kong: bool) -> Result<()> {
    if is_hong_kong {
        Err(signals_unavailable(command))
    } else {
        Ok(())
    }
}

/// How many rounds of percent-decoding a path gets before it is matched.
const MAX_PERCENT_DECODES: usize = 5;

/// Path segments as a URL parser would resolve them: tab, newline and carriage
/// return removed and `\` read as `/` (the WHATWG rules `reqwest` follows),
/// query and fragment dropped, `;` parameters dropped from each segment, empty
/// and `.` segments dropped, `..` applied, compared lowercase.
fn path_segments(path: &str) -> Vec<String> {
    let path: String = path
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .map(|c| if c == '\\' { '/' } else { c })
        .collect();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut segments: Vec<String> = Vec::new();
    for segment in path.split('/') {
        let segment = segment.split(';').next().unwrap_or_default().trim();
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s.to_ascii_lowercase()),
        }
    }
    segments
}

/// `path` percent-decoded until it stops changing, at most
/// [`MAX_PERCENT_DECODES`] times, so a double-encoded path cannot slip through.
/// The query is dropped first, so an encoded value in it stays in it.
fn fully_decoded(path: &str) -> String {
    let mut path = path.split(['?', '#']).next().unwrap_or_default().to_owned();
    for _ in 0..MAX_PERCENT_DECODES {
        let decoded = percent_encoding::percent_decode_str(&path)
            .decode_utf8_lossy()
            .into_owned();
        if decoded == path {
            break;
        }
        path = decoded;
    }
    path
}

/// The signal command a resolved path belongs to, if any.
fn signal_command_for_segments(segments: &[String]) -> Option<&'static str> {
    match segments {
        [v1, signals] if v1 == "v1" && signals == "signals" => Some("signals"),
        [v1, signals, _, ..] if v1 == "v1" && signals == "signals" => Some("signal"),
        _ => None,
    }
}

/// The signal command a REST path belongs to: `signals` for `/v1/signals`,
/// `signal` for `/v1/signals/<id>`. Lets the raw passthroughs (`serve`'s
/// `api.get` / `api.post`) refuse the same routes the commands do.
///
/// Matched twice — on the path as sent and on its fully decoded form — and a
/// hit on either refuses. Matching only the decoded form would let
/// `/v1/signals/x%2F..%2F..` through: decoded, its `..` climb out of
/// `/v1/signals`, but it is sent as is and the server need not decode `%2F`.
pub(crate) fn signal_command_for_path(path: &str) -> Option<&'static str> {
    signal_command_for_segments(&path_segments(path))
        .or_else(|| signal_command_for_segments(&path_segments(&fully_decoded(path))))
}

fn signal_to_json(s: &Signal) -> serde_json::Value {
    serde_json::json!({
        "id": s.id,
        "symbol": s.symbol,
        "company_name": s.company_name,
        "market": s.market,
        "title": s.title,
        "summary": s.summary,
        "strategy_id": s.strategy_id,
        "strategy_name": s.strategy_name,
        "recommend_by": s.recommend_by,
        "expression": s.expression,
        "key_fact_id": s.key_fact_id,
        "key_catalyst": s.key_catalyst,
        "analysis_price": s.analysis_price,
        "conservative_price": s.conservative_price,
        "benchmark_price": s.benchmark_price,
        "optimistic_price": s.optimistic_price,
        "outlook": s.outlook.to_string(),
        "outlook_desc": s.outlook_desc,
        "status": format!("{:?}", s.status),
        "created_at": fmt_rfc3339(s.created_at),
        "updated_at": fmt_rfc3339(s.updated_at),
    })
}

fn signals_to_json(resp: &SignalsResponse) -> serde_json::Value {
    serde_json::json!({
        "signals": resp.signals.iter().map(signal_to_json).collect::<Vec<_>>(),
        "total": resp.total,
    })
}

/// List strategy signals.
pub async fn cmd_signals(
    symbol: Option<String>,
    strategy_id: Option<String>,
    strategy_name: Option<String>,
    catalyst: Option<String>,
    catalyst_type: Option<String>,
    start: Option<String>,
    end: Option<String>,
    limit: Option<i32>,
    offset: Option<i32>,
    format: &OutputFormat,
) -> Result<()> {
    ensure_signals_allowed("signals", crate::auth::is_hong_kong_account())?;
    let opts = SignalsOptions {
        symbol_name: symbol,
        strategy_id,
        strategy_name,
        catalyst_name: catalyst,
        catalyst_type,
        start_time: start.map(|s| parse_datetime_start(&s)).transpose()?,
        end_time: end.map(|s| parse_datetime_end(&s)).transpose()?,
        limit,
        offset,
    };
    let resp = crate::openapi::signal().signals(opts).await?;

    if matches!(format, OutputFormat::Json) {
        println!(
            "{}",
            serde_json::to_string_pretty(&signals_to_json(&resp)).unwrap_or_default()
        );
        return Ok(());
    }

    if resp.signals.is_empty() {
        println!("No signals found.");
        return Ok(());
    }

    let headers = &[
        "id",
        "symbol",
        "title",
        "strategy",
        "outlook",
        "catalyst",
        "created_at",
    ];
    let rows = resp
        .signals
        .iter()
        .map(|s| {
            vec![
                s.id.clone(),
                s.symbol.clone(),
                truncate_width(&s.title, TITLE_WIDTH),
                s.strategy_name.clone(),
                s.outlook_desc.clone(),
                s.key_catalyst.clone(),
                fmt_rfc3339(s.created_at),
            ]
        })
        .collect();

    print_table(headers, rows, format);
    println!(
        "\nShowing {} of {} signals.",
        resp.signals.len(),
        resp.total
    );
    Ok(())
}

/// Show one signal, including the strategy analysis behind it.
pub async fn cmd_signal_detail(signal_id: String, format: &OutputFormat) -> Result<()> {
    ensure_signals_allowed("signal", crate::auth::is_hong_kong_account())?;
    let s = crate::openapi::signal().signal(signal_id).await?;

    if matches!(format, OutputFormat::Json) {
        let mut json = signal_to_json(&s);
        // The analysis travels as a JSON document inside a string; hand it over
        // as real JSON so `jq` can reach into it. Anything that does not parse
        // is passed through as the original string rather than dropped.
        json["analysis"] = serde_json::from_str(&s.json_data)
            .unwrap_or_else(|_| serde_json::Value::String(s.json_data.clone()));
        println!(
            "{}",
            serde_json::to_string_pretty(&json).unwrap_or_default()
        );
        return Ok(());
    }

    println!("{}", s.title);
    println!();
    println!("{:<14}{} {}", "Symbol", s.symbol, s.company_name);
    println!("{:<14}{} ({})", "Strategy", s.strategy_name, s.strategy_id);
    println!("{:<14}{}", "Catalyst", s.key_catalyst);
    println!("{:<14}{}", "Outlook", s.outlook_desc);
    println!(
        "{:<14}{} (conservative {} / benchmark {} / optimistic {})",
        "Price", s.analysis_price, s.conservative_price, s.benchmark_price, s.optimistic_price
    );
    println!("{:<14}{}", "Created", fmt_rfc3339(s.created_at));
    if !s.summary.is_empty() {
        println!();
        println!("{}", s.summary);
    }
    Ok(())
}

fn fact_to_json(f: &SecurityFact) -> serde_json::Value {
    serde_json::json!({
        "fact_id": f.fact_id,
        "fact_type": f.fact_type.to_string(),
        "direction": f.direction.to_string(),
        "occur_time": fmt_rfc3339(f.occur_time),
        "symbols": f.symbols_info.iter().map(|s| serde_json::json!({
            "symbol": s.symbol,
            "security_name": s.security_name,
        })).collect::<Vec<_>>(),
        "factors": f.factors.iter().map(|factor| serde_json::json!({
            "name": factor.name,
            "factor_groups": factor.factor_groups,
            "long_short_direction": factor.long_short_direction.to_string(),
            "trigger_condition": factor.trigger_condition,
            "anomaly_detection": {
                "anomaly_result": factor.anomaly_detection.anomaly_result,
                "significance_level": factor.anomaly_detection.significance_level,
                "test_method": factor.anomaly_detection.test_method,
                "thresholds": {
                    "low": factor.anomaly_detection.thresholds.low,
                    "medium": factor.anomaly_detection.thresholds.medium,
                    "high": factor.anomaly_detection.thresholds.high,
                },
            },
        })).collect::<Vec<_>>(),
        "data_source": f.data_source.iter().map(|d| serde_json::json!({
            "source_name": d.source_name,
            "type": d.source_type.to_string(),
            "url": d.url,
        })).collect::<Vec<_>>(),
        "nl_info": {
            "title": f.nl_info.title,
            "sub_title": f.nl_info.sub_title,
            "summary": f.nl_info.summary_tags().iter().map(|t| serde_json::json!({
                "tag": t.tag,
                "value": t.value,
            })).collect::<Vec<_>>(),
            "invest_anal": f.nl_info.invest_anal_tags().iter().map(|t| serde_json::json!({
                "tag": t.tag,
                "value": t.value,
            })).collect::<Vec<_>>(),
            "eli_explain": f.nl_info.eli_explain_tags().iter().map(|t| serde_json::json!({
                "tag": t.tag,
                "value": t.value,
            })).collect::<Vec<_>>(),
        },
    })
}

fn facts_to_json(facts: &[SecurityFact]) -> serde_json::Value {
    serde_json::Value::Array(facts.iter().map(fact_to_json).collect())
}

/// List the fact (catalyst) events for one security.
pub async fn cmd_security_facts(
    symbol: String,
    begin: Option<String>,
    end: Option<String>,
    limit: Option<i32>,
    format: &OutputFormat,
) -> Result<()> {
    let opts = SecurityFactsOptions {
        symbol,
        begin_time: begin.map(|s| parse_datetime_start(&s)).transpose()?,
        end_time: end.map(|s| parse_datetime_end(&s)).transpose()?,
        limit,
    };
    let facts = crate::openapi::signal().security_facts(opts).await?;

    if matches!(format, OutputFormat::Json) {
        println!(
            "{}",
            serde_json::to_string_pretty(&facts_to_json(&facts)).unwrap_or_default()
        );
        return Ok(());
    }

    if facts.is_empty() {
        println!("No facts found.");
        return Ok(());
    }

    let headers = &["occur_time", "type", "dir", "factors", "title"];
    let rows = facts
        .iter()
        .map(|f| {
            let factors = f
                .factors
                .iter()
                .map(|factor| factor.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            vec![
                fmt_rfc3339(f.occur_time),
                f.fact_type.to_string(),
                f.direction.to_string(),
                factors,
                truncate_width(&f.nl_info.title, TITLE_WIDTH),
            ]
        })
        .collect();

    print_table(headers, rows, format);
    Ok(())
}

pub(crate) fn schema_for_path(path: &[String]) -> Option<super::schema::ResponseSchema> {
    use super::schema::{field, schema, RootKind};

    match path.join(" ").as_str() {
        "signals" => Some(schema(
            "Strategy signal list (not available for Longbridge Hong Kong accounts)",
            RootKind::Object,
            vec![
                field("signals", "object[]", "Signals on this page"),
                field("total", "number", "Total signals matching the filters"),
            ],
        )),
        "signal" => Some(schema(
            "Strategy signal detail (not available for Longbridge Hong Kong accounts)",
            RootKind::Object,
            vec![
                field("id", "string", "Signal ID"),
                field("symbol", "string", "Security symbol"),
                field("company_name", "string", "Company name"),
                field("market", "string", "Trading market"),
                field("title", "string", "Signal headline"),
                field("summary", "string", "Signal summary in Markdown"),
                field("strategy_id", "string", "Strategy ID"),
                field("strategy_name", "string", "Strategy name"),
                field("recommend_by", "string", "Signal recommender"),
                field("expression", "string", "Strategy expression"),
                field("key_fact_id", "string", "Triggering fact ID"),
                field("key_catalyst", "string", "Triggering catalyst label"),
                field("analysis_price", "number", "Analysis price"),
                field("conservative_price", "number", "Conservative target price"),
                field("benchmark_price", "number", "Benchmark target price"),
                field("optimistic_price", "number", "Optimistic target price"),
                field("outlook", "string", "Strategy outlook"),
                field("outlook_desc", "string", "Localized outlook description"),
                field("status", "string", "Signal lifecycle status"),
                field("created_at", "string", "Creation time (RFC3339)"),
                field("updated_at", "string", "Last update time (RFC3339)"),
                field(
                    "analysis",
                    "object | string",
                    "Full strategy-specific analysis",
                ),
            ],
        )),
        "facts" => Some(schema(
            "Security catalyst facts",
            RootKind::Array,
            vec![
                field("fact_id", "string", "Fact ID"),
                field("fact_type", "string", "Fact type"),
                field("direction", "string", "Fact direction"),
                field("occur_time", "string", "Occurrence time (RFC3339)"),
                field("symbols", "object[]", "Related securities"),
                field("factors", "object[]", "Contributing factors"),
                field("data_source", "object[]", "Fact data sources"),
                field("nl_info", "object", "Natural-language fact details"),
            ],
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_signals_remain_valid_json_with_total() {
        let response = SignalsResponse {
            signals: Vec::new(),
            total: 0,
        };

        assert_eq!(
            signals_to_json(&response),
            json!({ "signals": [], "total": 0 })
        );
    }

    #[test]
    fn empty_facts_remain_a_valid_json_array() {
        assert_eq!(facts_to_json(&[]), json!([]));
    }

    #[test]
    fn refusal_is_neutral_and_says_not_to_retry() {
        let err = ensure_signals_allowed("signals", true).expect_err("Hong Kong is refused");
        assert_eq!(
            err.to_string(),
            "`longbridge signals` is not available for this account. \
             There is no equivalent; do not retry.",
            "message names the command and says not to retry"
        );
        assert!(
            ensure_signals_allowed("signal", false).is_ok(),
            "other accounts pass"
        );
    }

    #[test]
    fn signal_route_variants_are_all_recognised() {
        for path in [
            "/v1/signals",
            "v1/signals",
            "/v1/signals/",
            "/v1/signals?x=1",
            "/v1/signals;x=1",
            "/v1/./signals",
            "/v1/x/../signals",
            "//v1/signals",
            "/v1//signals",
            "/v1/%73ignals",
            "/v1/%2573ignals",
            "/v1/%252573ignals",
            "/V1/Signals",
            "/V1/SIGNALS",
            "/v1/signals%3Fx=1",
            "/v1%2Fsignals",
            "/v1/signals%2F",
            "/v1%5Csignals",
            "/v1\\signals",
            "/v1/sig\tnals",
            "/v1/sig\nnals\r",
        ] {
            assert!(
                signal_command_for_path(path).is_some(),
                "`{path}` is a signal route"
            );
        }
        for path in [
            "/v1/signals/sign_1",
            "/v1/signals/sign_1?x=1",
            "/v1/./signals/sign_1/",
            "/v1/%73ignals%2Fsign_1",
            "/v1/signals/x%2F..%2F..",
            "/v1/signals/x%252F..%252F..",
        ] {
            assert_eq!(
                signal_command_for_path(path),
                Some("signal"),
                "`{path}` is a signal detail"
            );
        }
    }

    #[test]
    fn other_routes_pass() {
        for path in [
            "/v1/security_facts",
            "/v1/security_facts?q=signals",
            "/v1/security_facts?q=%2Fv1%2Fsignals",
            "/v1/facts/security_facts",
            "/v1/signalsx",
            "/v1/quote/signals",
            "/v1/signals/../quote",
            "/v2/signals",
        ] {
            assert_eq!(
                signal_command_for_path(path),
                None,
                "`{path}` is not a signal route"
            );
        }
    }
}
