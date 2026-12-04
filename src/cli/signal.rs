use anyhow::Result;
use longbridge::signal::{
    SecurityFact, SecurityFactsOptions, Signal, SignalsOptions, SignalsResponse,
};
use percent_encoding::percent_decode_str;
use url::Url;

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
         There is no alternative; do not retry."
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

/// The signal command a REST path belongs to by the segment rules above:
/// `signals` for `/v1/signals`, `signal` for `/v1/signals/<id>`.
///
/// Matched twice — on the path as sent and on its fully decoded form — and a
/// hit on either refuses. Matching only the decoded form would let
/// `/v1/signals/x%2F..%2F..` through: decoded, its `..` climb out of
/// `/v1/signals`, but it is sent as is and the server need not decode `%2F`.
///
/// Only an extra check next to [`signal_command_for_url_path`], which looks at
/// the URL actually sent; this one also catches spellings a server may fold
/// into the signal routes (`//v1/signals`, `/v1/signals;x=1`, `/v1%5Csignals`).
pub(crate) fn signal_command_for_path(path: &str) -> Option<&'static str> {
    signal_command_for_segments(&path_segments(path))
        .or_else(|| signal_command_for_segments(&path_segments(&fully_decoded(path))))
}

/// The signal command the path of a final request URL belongs to, compared
/// lowercase as sent and after each round of percent-decoding (at most
/// [`MAX_PERCENT_DECODES`]): `signals` for `/v1/signals` (or `/v1/signals/`),
/// `signal` for anything under `/v1/signals/`.
fn signal_command_for_url_path(path: &str) -> Option<&'static str> {
    let mut current = path.to_owned();
    for _ in 0..=MAX_PERCENT_DECODES {
        let lower = current.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("/v1/signals") {
            if rest.is_empty() || rest == "/" {
                return Some("signals");
            }
            if rest.starts_with('/') {
                return Some("signal");
            }
        }
        let decoded = percent_decode_str(&current)
            .decode_utf8_lossy()
            .into_owned();
        if decoded == current {
            break;
        }
        current = decoded;
    }
    None
}

/// The error for a raw request path that does not stay on the API host. Not
/// tied to an account: such a path is refused for everyone.
fn invalid_request_path(path: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "`{path}` is not a valid API path. \
         A path must start with `/` and stay on the API host; do not retry."
    )
}

/// The signal command a raw request for `path` on `base_url` reaches, judged
/// on the URL actually sent rather than on `path` alone.
///
/// The SDK sends to `format!("{base_url}{path}")`, parsed by `reqwest` with
/// the `url` crate; the same is done here, so `:443/v1/signals` or
/// `@host/v1/signals` resolve to what the server sees. A path that does not
/// start with `/`, does not parse, or lands on another scheme, host or port is
/// an error for every account. Otherwise the final URL's path is matched by
/// [`signal_command_for_url_path`], and `path` itself by
/// [`signal_command_for_path`]; a hit on either is a signal route.
pub(crate) fn signal_command_for_request(
    base_url: &str,
    path: &str,
) -> Result<Option<&'static str>> {
    if !path.starts_with('/') {
        return Err(invalid_request_path(path));
    }
    let base = Url::parse(base_url).map_err(|_| invalid_request_path(path))?;
    let target =
        Url::parse(&format!("{base_url}{path}")).map_err(|_| invalid_request_path(path))?;
    if target.scheme() != base.scheme()
        || target.host_str() != base.host_str()
        || target.port_or_known_default() != base.port_or_known_default()
    {
        return Err(invalid_request_path(path));
    }
    Ok(signal_command_for_url_path(target.path()).or_else(|| signal_command_for_path(path)))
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

/// Request paths shared by the refusal tests here and in `api.rs`.
#[cfg(test)]
pub(crate) mod test_samples {
    /// Spellings of the signal routes, each refused for a Hong Kong account.
    pub(crate) const SIGNAL_ROUTES: &[&str] = &[
        "/v1/signals",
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
        "/v1/signals/sign_1",
        "/v1/signals/sign_1?x=1",
        "/v1/./signals/sign_1/",
        "/v1/%73ignals%2Fsign_1",
        "/v1/signals/x%2F..%2F..",
        "/v1/signals/x%252F..%252F..",
        "/v1/signals/..;/x",
        "/v1/signals/%20../x",
    ];

    /// Paths that do not start with `/`: refused for every account, since
    /// glued to the base URL they can reach a different host, port or route.
    pub(crate) const INVALID_PATHS: &[&str] = &[
        "v1/signals",
        ":443/v1/signals",
        "@openapi.longbridge.com/v1/signals",
        ".evil.example/v1/quote",
        "",
    ];

    /// Routes that are not signal routes and stay allowed.
    pub(crate) const OTHER_ROUTES: &[&str] = &[
        "/v1/security_facts",
        "/v1/security_facts?q=signals",
        "/v1/security_facts?q=%2Fv1%2Fsignals",
        "/v1/facts/security_facts",
        "/v1/signalsx",
        "/v1/quote/signals",
        "/v1/signals/../quote",
        "/v2/signals",
    ];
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
             There is no alternative; do not retry.",
            "message names the command and says not to retry"
        );
        let err = ensure_signals_allowed("signal", true).expect_err("Hong Kong is refused");
        assert_eq!(
            err.to_string(),
            "`longbridge signal` is not available for this account. \
             There is no alternative; do not retry.",
            "the detail command reads the same way"
        );
        assert!(
            ensure_signals_allowed("signal", false).is_ok(),
            "other accounts pass"
        );
    }

    use super::test_samples::{INVALID_PATHS, OTHER_ROUTES, SIGNAL_ROUTES};

    const BASE: &str = "https://openapi.longbridge.com";

    #[test]
    fn signal_routes_are_recognised_on_the_final_url() {
        for path in SIGNAL_ROUTES {
            assert!(
                signal_command_for_request(BASE, path)
                    .expect("a path starting with `/` stays on the host")
                    .is_some(),
                "`{path}` is a signal route"
            );
        }
        for (path, command) in [
            ("/v1/signals", "signals"),
            ("/v1/signals/", "signals"),
            ("/V1/SIGNALS?x=1", "signals"),
            ("/v1/signals/sign_1", "signal"),
            ("/v1/%73ignals%2Fsign_1", "signal"),
            ("/v1/signals/..;/x", "signal"),
            ("/v1/signals/%20../x", "signal"),
        ] {
            assert_eq!(
                signal_command_for_request(BASE, path).expect("valid path"),
                Some(command),
                "`{path}` is `{command}`"
            );
        }
    }

    #[test]
    fn dot_like_segments_the_parser_keeps_stay_in_signals() {
        for path in ["/v1/signals/..;/x", "/v1/signals/%20../x"] {
            let url = Url::parse(&format!("{BASE}{path}")).expect("parses");
            assert!(
                url.path().starts_with("/v1/signals/"),
                "the parser keeps `{path}` under /v1/signals/, got {}",
                url.path()
            );
        }
    }

    #[test]
    fn paths_off_the_base_url_are_refused_for_everyone() {
        for path in INVALID_PATHS {
            let err = signal_command_for_request(BASE, path)
                .expect_err("a path not starting with `/` is refused");
            assert!(
                err.to_string().contains("is not a valid API path"),
                "`{path}` is refused as invalid, got: {err}"
            );
        }
        assert!(
            signal_command_for_request("not a url", "/v1/quote").is_err(),
            "an unparsable base URL refuses rather than guesses"
        );
    }

    #[test]
    fn other_routes_pass() {
        for path in OTHER_ROUTES {
            assert_eq!(
                signal_command_for_request(BASE, path).expect("valid path"),
                None,
                "`{path}` is not a signal route"
            );
        }
    }
}
