use crate::tui::widgets::Terminal;
use clap::{CommandFactory, FromArgMatches};
use std::io::Write;
use std::time::Instant;

/// `print!`, `println!`, `eprint!` and `eprintln!` that end the run quietly
/// when the reader has closed the pipe, shadowing the prelude macros for the
/// whole crate.
///
/// Defined before the module declarations below, which is what puts them in
/// textual scope for every module in the binary — the only way to cover all
/// ~700 existing call sites without rewriting each one, and the only way for
/// new ones to be covered by default. See `utils::stdio` for why a closed
/// stdout must not be a panic here, and why `SIGPIPE` is left ignored.
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::utils::stdio::write_stdout(::std::format_args!($($arg)*), false)
    };
}

macro_rules! println {
    () => {
        $crate::utils::stdio::write_stdout(::std::format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::utils::stdio::write_stdout(::std::format_args!($($arg)*), true)
    };
}

macro_rules! eprint {
    ($($arg:tt)*) => {
        $crate::utils::stdio::write_stderr(::std::format_args!($($arg)*), false)
    };
}

macro_rules! eprintln {
    () => {
        $crate::utils::stdio::write_stderr(::std::format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::utils::stdio::write_stderr(::std::format_args!($($arg)*), true)
    };
}

pub mod ai;
/// Sensors Analytics. `analytics::core` is shared verbatim with the desktop
/// app; everything terminal-specific lives beside it in `analytics/mod.rs`.
pub mod analytics;
pub mod auth;
pub mod cli;
pub mod data;
pub mod locale;
pub mod logger;
pub mod openapi;
#[cfg_attr(target_family = "windows", path = "os/windows.rs")]
#[cfg_attr(target_family = "unix", path = "os/unix.rs")]
pub mod os;
pub mod region;
pub mod secure_storage;
pub mod tui;
pub mod update;
pub mod utils;

#[macro_use]
extern crate rust_i18n;
i18n!("locales");

/// Command line arguments (kept for TUI compatibility via `crate::Args`)
#[derive(Clone, Debug)]
pub struct Args {
    pub logout: bool,
}

/// One failed command, as reported on stderr.
#[derive(Debug, Default)]
struct ErrorReport {
    /// The first line after `Error: ` in table output.
    headline: String,
    /// Business code from the API, when the error carries one.
    code: Option<u64>,
    /// The server's (or the error's own) message, sanitised.
    message: String,
    trace_id: Option<String>,
    /// Follow-up guidance, each printed as its own paragraph.
    hints: Vec<String>,
    /// Symbols the command could not resolve, each with a stable `status`.
    symbols: Vec<cli::quote::SymbolIssue>,
    /// The headline already spells out `symbols` (a batch lookup's own
    /// error), so table output must not repeat them as hints.
    symbols_in_headline: bool,
}

/// Build the report for `e` raised by `command` (its clap path, e.g. `quote`
/// or `watchlist pin`).
fn error_report(e: &anyhow::Error, command: &str) -> ErrorReport {
    use longbridge::{httpclient::HttpClientError, wsclient::WsClientError, Error as LbError};
    // Strip terminal control/escape sequences from server-controlled text
    // before it hits stderr, so a hostile API error cannot repaint the
    // terminal. Reuses the shared helper (keeps newlines/tabs).
    use crate::utils::text::strip_control_chars as sanitize_server_text;

    if let Some(lb_err) = e.downcast_ref::<LbError>() {
        match lb_err {
            LbError::HttpClient(HttpClientError::OpenApi {
                code,
                message,
                trace_id,
            }) => {
                let message = sanitize_server_text(message);
                let code_u64 = u64::try_from(*code).unwrap_or(0);
                let mut hints = Vec::new();
                // Mirror the WS branch: when the HTTP quote path reports
                // `301604 no quote access` for an option-quote command, append
                // the OPRA-permission guidance so the migration to HTTP does not
                // lose the hint the WebSocket path showed.
                if let Some(guidance) = http_openapi_guidance(*code, std::env::args()) {
                    hints.push(guidance.to_owned());
                }
                hints.extend(scope_guidance(code_u64, command));
                return ErrorReport {
                    headline: format!("API error (code {code}): {message}"),
                    code: Some(code_u64),
                    message,
                    trace_id: (!trace_id.is_empty()).then(|| sanitize_server_text(trace_id)),
                    hints,
                    symbols: e
                        .downcast_ref::<cli::quote::SymbolHint>()
                        .map(|hint| hint.0.clone())
                        .into_iter()
                        .collect(),
                    symbols_in_headline: false,
                };
            }
            LbError::WsClient(WsClientError::ResponseError {
                status,
                detail: Some(detail),
            }) => {
                let message = sanitize_server_text(&detail.msg);
                let mut hints = Vec::new();
                if let Some(guidance) =
                    option_quote_permission_guidance(detail.code, std::env::args())
                {
                    hints.push(guidance.to_owned());
                }
                hints.extend(scope_guidance(detail.code, command));
                return ErrorReport {
                    headline: format!(
                        "WebSocket error (status={status}, code={}): {message}",
                        detail.code
                    ),
                    code: Some(detail.code),
                    message,
                    hints,
                    ..ErrorReport::default()
                };
            }
            LbError::WsClient(WsClientError::ConnectionClosed {
                reason: Some(reason),
            }) => {
                let message = sanitize_server_text(&reason.message);
                return ErrorReport {
                    headline: format!("Connection closed ({:?}): {message}", reason.code),
                    message,
                    ..ErrorReport::default()
                };
            }
            _ => {}
        }
    }

    // Network-layer failures (`HttpClientError::Http`, WebSocket connect
    // errors) carry no structured detail, so they fall through to the raw
    // message here.
    let rendered = sanitize_server_text(&format!("{e:#}"));
    let symbols = e
        .downcast_ref::<cli::quote::UnresolvedSymbols>()
        .map(|u| u.0.clone())
        .unwrap_or_default();
    ErrorReport {
        headline: rendered.clone(),
        hints: cn_access_point_guidance(&rendered)
            .map(str::to_owned)
            .into_iter()
            .collect(),
        message: rendered,
        symbols_in_headline: !symbols.is_empty(),
        symbols,
        ..ErrorReport::default()
    }
}

/// Render a report for stderr. With `--format json` it is one JSON object, so
/// a caller that parses output never has to scrape prose:
/// `{"error": {"code", "message", "trace_id", "hints", "symbols"}}`, where
/// `symbols` lists each unresolved symbol with a language-independent
/// `status` (`no_data` | `suggest` | `unknown` | `unchecked`).
fn render_error(report: &ErrorReport, format: &cli::OutputFormat) -> String {
    match format {
        cli::OutputFormat::Json => serde_json::json!({
            "error": {
                "code": report.code,
                "message": report.message,
                "trace_id": report.trace_id,
                "hints": report.hints,
                "symbols": report.symbols,
            }
        })
        .to_string(),
        cli::OutputFormat::Pretty => {
            use std::fmt::Write as _;
            let mut out = format!("Error: {}", report.headline);
            // Writing to a `String` cannot fail.
            if let Some(trace_id) = &report.trace_id {
                let _ = write!(out, "\n  trace_id: {trace_id}");
            }
            for hint in &report.hints {
                let _ = write!(out, "\n\n{hint}");
            }
            if !report.symbols_in_headline {
                for issue in &report.symbols {
                    let _ = write!(out, "\n\nHint: {}", issue.message);
                }
            }
            out
        }
    }
}

fn print_cli_error(e: &anyhow::Error, format: &cli::OutputFormat, command: &str) {
    eprintln!(
        "{}",
        render_error(&cli_error_report(e, format, command), format)
    );
}

/// [`error_report`] plus what depends on the output format: with
/// `--format json` a renamed command's note rides in `hints` (table mode
/// printed it as a warning before the call), so stderr stays one object.
fn cli_error_report(e: &anyhow::Error, format: &cli::OutputFormat, command: &str) -> ErrorReport {
    let mut report = error_report(e, command);
    if let (cli::OutputFormat::Json, Some(new)) = (format, cli::renamed_command(command)) {
        report.hints.push(format!(
            "`longbridge {command}` is renamed to `{new}`; the old name will be removed in a later release"
        ));
    }
    report
}

/// Guidance for a failed request against the China Mainland access point.
///
/// A client outside China Mainland can end up pinned to `longbridge.cn` — by a
/// region cache written while travelling, or by a proxy that exits in China —
/// and then every request fails to connect. The bare transport error names the
/// host but gives no hint that the host is the problem, or that it can be
/// overridden.
fn cn_access_point_guidance(rendered: &str) -> Option<&'static str> {
    let is_connect_failure = rendered.contains("error sending request")
        || rendered.contains("Connect")
        || rendered.contains("timeout")
        || rendered.contains("dns error");

    (rendered.contains("longbridge.cn") && is_connect_failure).then_some(
        "This request used the China Mainland access point (longbridge.cn),\n\
         which is normally unreachable from outside China Mainland.\n\
         Re-detect: longbridge check\n\
         Override:  LONGBRIDGE_REGION=global longbridge <command>",
    )
}

fn is_option_quote_command(args: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    let positional: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .filter(|arg| !arg.starts_with('-'))
        .collect();

    positional
        .windows(2)
        .any(|pair| pair[0] == "option" && pair[1] == "quote")
}

/// Guidance for an HTTP `OpenApi` error. The HTTP response envelope carries the
/// business code as an `i32`; map it to the shared [`option_quote_permission_guidance`]
/// (used by both the WS and HTTP error branches) so an option-quote `301604`
/// keeps its OPRA hint over HTTP. A negative/garbage code yields no guidance.
fn http_openapi_guidance(
    code: i32,
    args: impl IntoIterator<Item = impl AsRef<str>>,
) -> Option<&'static str> {
    option_quote_permission_guidance(u64::try_from(code).unwrap_or(0), args)
}

/// The gateway rejects a call whose API is bound to an OAuth scope the token
/// was not granted with this code.
const SCOPE_NOT_AUTHORIZED_CODE: u64 = 403_308;

/// Guidance for a call outside the token's authorized scopes.
///
/// The CLI requests no scopes itself: the consent screen offers them and the
/// user ticks them, so the fix is always to log in again and grant the missing
/// one. Which one follows from the command: `watchlist` needs Watchlist,
/// everything else behind this code is an account or trading API. The consent
/// screen offers the trading scopes only to accounts with a securities
/// account, so that guidance also covers the option never appearing.
fn scope_guidance(error_code: u64, command: &str) -> Option<String> {
    if error_code != SCOPE_NOT_AUTHORIZED_CODE {
        return None;
    }
    let is_watchlist = command.split(' ').next() == Some("watchlist");
    Some(if is_watchlist {
        t!("ScopeGuidance.Watchlist").to_string()
    } else {
        t!("ScopeGuidance.Trading").to_string()
    })
}

fn option_quote_permission_guidance(
    error_code: u64,
    args: impl IntoIterator<Item = impl AsRef<str>>,
) -> Option<&'static str> {
    (error_code == 301_604 && is_option_quote_command(args)).then_some(
        "US option quotes require the \"OPRA US Options\" OpenAPI market data permission.\n\
         OpenAPI permissions are separate from App / PC / Web permissions.\n\
         Subscribe: https://open.longbridge.com/pricing/\n\
         Check access: longbridge auth status",
    )
}

/// The subcommand the user ran, as clap resolved it: `"kline"`, `"alert add"`.
///
/// Taken from the parse rather than from a rescan of `argv`, which is the only
/// way to get this right. Scanning cannot tell a subcommand from a global
/// option's value (`--lang zh`), loses the second level entirely (`alert add`
/// reads as `alert`), and needs an `unknown` bucket for anything it fails to
/// recognise. clap already knows the answer; this asks it.
///
/// Names only — never argument values, which carry symbols, account numbers and
/// order details.
fn command_path(matches: &clap::ArgMatches) -> String {
    let mut path = Vec::new();
    let mut current = matches;
    // Two levels is every group this CLI has (`alert add`, `auth login`).
    while let Some((name, sub)) = current.subcommand() {
        path.push(name.to_owned());
        current = sub;
    }
    path.join(" ")
}

#[tokio::main]
async fn main() {
    match cli::schema::handle_schema_args(std::env::args_os()) {
        Ok(cli::schema::SchemaOutcome::NotRequested) => {}
        Ok(cli::schema::SchemaOutcome::Handled) => return,
        Ok(cli::schema::SchemaOutcome::Error) => std::process::exit(1),
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }

    let _guard = logger::init();

    // Clean up leftover .old binary from a previous Windows update.
    update::cleanup_old_binary();

    // Parsed through `ArgMatches` rather than `Cli::parse()` so the resolved
    // subcommand path is available for reporting; the typed value is the same
    // one `parse` would have produced.
    let matches = cli::Cli::command().get_matches();
    let cli = cli::Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let verbose = cli.verbose;
    let command = command_path(&matches);

    locale::init(cli.lang.as_deref());
    rust_i18n::set_locale(locale::get());

    // `agent --skill` prints a static, built-in document: no auth, no
    // network. Handle it before the region-cache refresh (and the background
    // version check) so it stays reliably offline and instant, which is what
    // makes it usable from a harness bootstrap step.
    if let Some(cli::Commands::Agent { skill: true, .. }) = &cli.command {
        cli::agent::skills::print_skills_doc();
        return;
    }

    // The same reasoning covers every request that is answerable without the
    // network: decide it here, before the region probe and `init_contexts`.
    // Reaching these from `dispatch` would be too late — a logged-out user
    // asking `longbridge agent` what it can do would get an auth failure
    // instead of the help they asked for.
    match &cli.command {
        // A command group with no subcommand: show the options, exit like
        // clap does for a missing mandatory subcommand.
        Some(cli::Commands::Agent { cmd: None, .. }) => {
            cli::exit_with_subcommand_help("agent");
        }
        // `--interactive` needs a terminal to prompt on, so it cannot be
        // combined with machine-readable output. Rejecting it here keeps the
        // failure free of any token refresh or region request.
        Some(cli::Commands::Agent { cmd: Some(sub), .. }) => {
            if let Err(e) = cli::agent::chat::ensure_interactive_supported_for(sub, &cli.format) {
                eprintln!("Error: {e}");
                std::process::exit(1);
            }
        }
        // `deposits 123` / `withdrawals foo`: a usage error, answered with the
        // `detail` form and clap's usage exit code, before any login prompt.
        Some(
            cli::Commands::Deposits {
                stray, cmd: None, ..
            }
            | cli::Commands::Withdrawals {
                stray, cmd: None, ..
            },
        ) if !stray.is_empty() => {
            let list = if matches!(cli.command, Some(cli::Commands::Deposits { .. })) {
                "deposits"
            } else {
                "withdrawals"
            };
            if let Some(e) = cli::stray_words_error(list, stray) {
                print_cli_error(&e, &cli.format, &command);
                std::process::exit(2);
            }
        }
        // A name renamed after 0.35.0: warn before any network work, so the
        // warning shows even when login or the request fails.
        Some(cli::Commands::DepositDetail { .. } | cli::Commands::WithdrawalDetail { .. }) => {
            cli::warn_renamed(&command, &cli.format);
        }
        // Strategy signals are not offered to Longbridge Hong Kong accounts.
        // The account is read from the stored token, so the refusal needs no
        // request; a logged-out user goes on to the login prompt instead, and
        // the command checks again once signed in.
        Some(cli::Commands::Signals { .. } | cli::Commands::Signal { .. })
            if auth::has_stored_access_token() =>
        {
            let name = if matches!(cli.command, Some(cli::Commands::Signals { .. })) {
                "signals"
            } else {
                "signal"
            };
            if let Err(e) = cli::signal::ensure_signals_allowed(name, auth::is_hong_kong_account())
            {
                print_cli_error(&e, &cli.format, &command);
                std::process::exit(1);
            }
        }
        _ => {}
    }

    // Re-probe the access-point region if the cached verdict has gone stale.
    // Usually a no-op; only the first run after the cache TTL expires waits.
    // `check` detects unconditionally, so skip the routine refresh for it.
    //
    // Then measure both access points in the background and repin to whichever
    // actually serves this client better. Geolocation is only a guess at that,
    // and correcting it used to require the user to run `check` — which nobody
    // does until they are already suffering. Never awaited: the verdict is read
    // at the next startup, where swapping costs nothing.
    if !matches!(cli.command, Some(cli::Commands::Check)) {
        region::refresh_region_cache().await;
        region::spawn_latency_repin();
    }

    // Kick off background version check to refresh the update cache for the next run.
    update::spawn_version_check();

    // Show release notes URL once after a version change (e.g. brew upgrade, manual install).
    update::check_and_show_release_notes();

    // Armed before the dispatch, not inside it: several commands (auth, tui, ai,
    // completion, acp) have match arms of their own, so anything wired into the
    // catch-all arm would silently miss them — which it did, until a run of
    // `auth status` produced no event at all.
    //
    // Before the OpenAPI context too: a command that fails to authenticate is
    // exactly the kind worth recording.
    //
    // `completion` is the one command left out. The README has users put
    // `source <(longbridge completion zsh)` in their shell profile, so it runs
    // on every new shell — reporting there would make it the most-used command
    // in the product by a wide margin, and would put a network round trip in
    // front of every prompt.
    let reports = !matches!(cli.command, Some(cli::Commands::Completion { .. }));
    // Worked out once and used for both decisions below. `ai`, `serve` and `acp`
    // stay open, so they beat and report on entry; deciding that from a second
    // list of subcommands further down is how the two lists drift apart.
    let shape = match &cli.command {
        Some(cli::Commands::Tui) => analytics::Shape::Tui,
        Some(cli::Commands::Ai { .. } | cli::Commands::Serve | cli::Commands::Acp { .. }) => {
            analytics::Shape::Session
        }
        _ => analytics::Shape::Command,
    };
    if reports {
        analytics::init(shape);
        analytics::install_crash_hook();
    }
    // `tui` is left out here as well: it reports its own launch event, and
    // counting it as a command too would double every total.
    if reports && cli.command.is_some() && !matches!(cli.command, Some(cli::Commands::Tui)) {
        analytics::arm_command(command.clone());
        // A session is killed far more often than it exits, so its run event
        // goes out now; a one-shot command reports on the way out instead, where
        // it can say how it went. See `analytics`.
        if shape.reports_on_entry() {
            analytics::report_started();
        }
    }

    match cli.command {
        None => {
            // No subcommand: print help and exit. Rendered to a string and
            // printed rather than written straight to stdout by clap, so a
            // closed reader takes the shared broken-pipe path instead of
            // clap's `unwrap`.
            print!("{}", cli::Cli::command().render_help());
            println!();
        }

        Some(cli::Commands::Tui) => {
            tracing::info!("App started");
            analytics::track(analytics::event::TUI_LAUNCH, serde_json::json!({}));
            let (quote_receiver, _) = match openapi::init_contexts().await {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("OAuth2 authentication failed: {e}");
                    return;
                }
            };
            if let Err(e) = openapi::quote().member_id().await {
                print_cli_error(&anyhow::anyhow!(e), &cli::OutputFormat::Pretty, &command);
                return;
            }
            tracing::info!("OpenAPI initialized successfully");

            let hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                // Recorded before the terminal is restored, so a panic during
                // the restore itself still leaves a report for the next run.
                analytics::note_crash(&info.to_string());
                Terminal::exit_full_screen();
                hook(info);
            }));

            let _ = std::io::stdout().write_all(b"\n");
            let _ = std::io::stdout().flush();

            Terminal::enter_full_screen();
            tui::app::run(Args { logout: false }, quote_receiver).await;
            Terminal::exit_full_screen();
            // The page on screen at exit is left here, or its time is missing
            // from every total — a view with no matching leave.
            analytics::leave_page();
            // The TUI outlives its own requests while running, but its last
            // ones are raised on the way out — after this point the runtime
            // goes away and anything unsent goes with it.
            analytics::flush().await;
            return;
        }

        // `longbridge ai`: the interactive LongbridgeAI chat TUI. Needs a live
        // context, so a failed init exits (a prompt turn cannot run without it).
        Some(cli::Commands::Ai { agent }) => {
            // Hydrate the persisted chat preferences (tool-call display, quote
            // cards, notifications, the ticker tape). The market TUI does this on
            // startup; `longbridge ai` launches on its own, so without this the
            // Settings view would forget every change on the next launch.
            crate::tui::settings::load_and_apply();
            // The chat opens signed out. Everything that needs credentials is
            // guarded inside it, and Settings offers to sign in — which then builds
            // the contexts in place, so the reader carries on in the same session.
            // Refusing to start was the wrong call: signing in is the one thing you
            // would come here to do without a token.
            let quote_receiver: Option<ai::QuoteStream> = match openapi::init_contexts().await {
                Ok((rx, _)) => Some(Box::pin(rx)),
                Err(_) => None,
            };

            // Reported after the contexts are built, because whether the chat
            // opened signed in is the interesting half: it opens either way, and
            // a reader who arrives without a token behaves nothing like one who
            // arrives with one.
            ai::analytics::launch(&agent, quote_receiver.is_some());

            let hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                // `ai::run` also turns on bracketed paste and focus reporting;
                // `exit_full_screen` only undoes the alternate screen and mouse
                // capture, so disable them here too or a panic leaves the
                // terminal echoing paste brackets and focus escapes.
                let _ = crossterm::execute!(
                    std::io::stdout(),
                    crossterm::event::DisableBracketedPaste,
                    crossterm::event::DisableFocusChange,
                );
                Terminal::exit_full_screen();
                hook(info);
            }));

            // Detect the terminal background before full-screen setup turns on
            // mouse capture and focus reporting: their event bytes otherwise
            // corrupt the OSC 11 reply while it's being read (Ghostty then comes
            // back as "unsupported" and the palette wrongly falls back to dark).
            // Latches the palette once for the whole AI session.
            ai::theme::detect();
            Terminal::enter_full_screen();
            let result = ai::run(agent, quote_receiver).await;
            Terminal::exit_full_screen();
            match result {
                // Signing in or out is reported here, outside the alternate
                // screen — printed inside it, the message would scroll away with
                // it.
                Ok(Some(note)) => println!("{note}"),
                Ok(None) => {}
                Err(e) => eprintln!("Error: {e}"),
            }
            // Same as the market TUI: the view open at exit needs its leave, or
            // its time is missing from every total.
            analytics::leave_page();
            // This arm returns rather than falling through to the flush at the
            // end of `main`, so it has to flush for itself. Without this the
            // chat's own events — including the last turn of the session — were
            // cancelled with the runtime and never sent. The run event itself
            // has already gone out: a session reports on the way in.
            analytics::flush().await;
            return;
        }

        // `serve` is the only command that keeps the market WebSocket: every
        // other one discards the push stream after `init_contexts`.
        Some(cli::Commands::Serve) => {
            let (quote_receiver, _) = match openapi::init_contexts().await {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("Authentication failed: {e}");
                    analytics::flush().await;
                    std::process::exit(1);
                }
            };
            if let Err(e) = openapi::quote().member_id().await {
                print_cli_error(&anyhow::anyhow!(e), &cli::OutputFormat::Pretty, &command);
                analytics::flush().await;
                std::process::exit(1);
            }
            if let Err(e) = cli::serve::run(quote_receiver).await {
                eprintln!("Error: {e}");
                analytics::flush().await;
                std::process::exit(1);
            }
            analytics::flush().await;
            return;
        }

        Some(cli::Commands::Init { invite_code }) => {
            if let Err(e) = cli::init::cmd_init(&invite_code) {
                eprintln!("Error: {e}");
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
        }

        Some(cli::Commands::Check) => {
            if let Err(e) = cli::check::cmd_check(&cli.format).await {
                print_cli_error(&e, &cli.format, &command);
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
        }

        Some(cli::Commands::Update {
            release_notes,
            force,
        }) => {
            if release_notes {
                if let Err(e) = update::cmd_release_notes().await {
                    eprintln!("Error: {e}");
                    analytics::finish_command(analytics::Outcome::Error).await;
                    std::process::exit(1);
                }
            } else if let Err(e) = update::cmd_update(verbose, force).await {
                eprintln!("Error: {e}");
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
            analytics::finish_command(analytics::Outcome::Ok).await;
            return;
        }

        Some(cli::Commands::Auth {
            cmd:
                cli::AuthCmd::Login {
                    auth_code: Some(code),
                    client_name,
                    ..
                },
        }) => {
            // `--auth-code <CODE>` (non-empty): exchange an authorization code in
            // a single synchronous call. `--auth-code` with no value falls back to
            // the browser Authorization Code flow.
            let result = if code.is_empty() {
                auth::auth_code_login(client_name).await
            } else {
                auth::auth_code_exchange_login(&code).await
            };
            if let Err(e) = result {
                eprintln!("Authentication failed: {e:#}");
                analytics::finish_command(analytics::Outcome::AuthFailed).await;
                std::process::exit(1);
            }
        }

        // ACP clients start terminal auth by re-running the launch command with
        // the auth method's args appended, i.e. `longbridge acp auth login`.
        // That alias lands here and behaves like a plain `longbridge auth login`.
        Some(
            cli::Commands::Auth {
                cmd:
                    cli::AuthCmd::Login {
                        auth_code: None,
                        client_name,
                        verbose,
                    },
            }
            | cli::Commands::Acp {
                cmd:
                    Some(cli::AcpCmd::Auth {
                        action: cli::AcpAuthAction::Login,
                        client_name,
                        verbose,
                    }),
                ..
            },
        ) => {
            if let Err(e) = auth::device_login(verbose, client_name).await {
                eprintln!("Authentication failed: {e:#}");
                analytics::finish_command(analytics::Outcome::AuthFailed).await;
                std::process::exit(1);
            }
        }

        Some(
            cli::Commands::Auth {
                cmd: cli::AuthCmd::Logout,
            }
            | cli::Commands::Acp {
                cmd:
                    Some(cli::AcpCmd::Auth {
                        action: cli::AcpAuthAction::Logout,
                        ..
                    }),
                ..
            },
        ) => match auth::clear_token().await {
            Ok(()) => println!("Successfully logged out."),
            Err(e) => {
                eprintln!("Failed to clear credentials: {e}");
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
        },

        Some(cli::Commands::Auth {
            cmd: cli::AuthCmd::Status { market },
        }) => {
            if let Err(e) = cli::auth::cmd_auth_status(&cli.format, &market).await {
                eprintln!("Error: {e}");
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
        }

        Some(cli::Commands::Completion { shell }) => {
            cli::completion::cmd_completion(shell);
        }

        Some(cli::Commands::Acp { agent_id, cmd: _ }) => {
            let agent_id = agent_id
                .or_else(|| std::env::var("LONGBRIDGE_AGENT_ID").ok())
                .unwrap_or_else(|| cli::agent::DEFAULT_AGENT_UID.to_string());
            let auth_methods = vec![longbridge_ai_acp::acp::schema::v1::AuthMethod::Terminal(
                longbridge_ai_acp::acp::schema::v1::AuthMethodTerminal::new(
                    "longbridge-login",
                    "Log in to Longbridge",
                )
                .description("Authenticate with Longbridge OAuth in an interactive terminal")
                .args(vec!["auth".into(), "login".into()]),
            )];
            let result = longbridge_ai_acp::serve_stdio_with_auth_methods(
                openapi::AuthenticationRequiredAgent::new(&agent_id),
                auth_methods,
            )
            .await;
            if let Err(e) = result {
                print_cli_error(&anyhow::anyhow!(e), &cli::OutputFormat::Pretty, &command);
                analytics::flush().await;
                std::process::exit(1);
            }
        }

        // `Agent { skill: true }` never reaches here: it is handled above,
        // before any network work.
        Some(cmd) => {
            let start = verbose.then(Instant::now);
            // CLI mode: init contexts (auth), then dispatch
            let http_url = match openapi::init_contexts().await {
                Ok((_, http_url)) => http_url,
                Err(e) => {
                    // Not being logged in is the first error an agent meets, so
                    // `--format json` must report it as JSON like any other.
                    match cli.format {
                        cli::OutputFormat::Json => print_cli_error(
                            &e.context("Authentication failed"),
                            &cli.format,
                            &command,
                        ),
                        cli::OutputFormat::Pretty => eprintln!("Authentication failed: {e}"),
                    }
                    // Reported before exiting: a failure to authenticate is
                    // exactly the kind of run worth knowing about, and
                    // `process::exit` gives background tasks no chance to run.
                    analytics::finish_command(analytics::Outcome::AuthFailed).await;
                    std::process::exit(1);
                }
            };
            if verbose {
                eprintln!("* Host: {http_url}");
            }
            if let Err(e) = cli::dispatch(cmd, &cli.format, cli.verbose).await {
                print_cli_error(&e, &cli.format, &command);
                analytics::finish_command(analytics::Outcome::Error).await;
                std::process::exit(1);
            }
            if let Some(t) = start {
                let _ = std::io::stdout().flush();
                eprintln!("* Elapsed: {:.3}s", t.elapsed().as_secs_f64());
            }
        }
    }

    update::notify_if_update_available();

    // Every path that reaches here is about to return from `main`, which drops
    // the runtime and cancels anything still sending. The exits above report on
    // their own; this covers the rest.
    analytics::finish_command(analytics::Outcome::Ok).await;
}

#[cfg(test)]
mod command_path_tests {
    use super::command_path;
    use clap::CommandFactory;

    /// Built on a thread of its own because this CLI's clap tree is deep enough
    /// to overflow a test thread's default stack while it is being constructed —
    /// a property of the tree's size in a debug build, not of the parse.
    fn path_of<const N: usize>(args: [&str; N]) -> String {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || command_path(&crate::cli::Cli::command().get_matches_from(args)))
            .expect("spawn")
            .join()
            .expect("parse")
    }

    /// The plain case, and the reason the name is worth reporting at all.
    #[test]
    fn names_the_command() {
        assert_eq!(path_of(["longbridge", "quote", "700.HK"]), "quote");
    }

    /// A group's second level is where the interesting distinction lives:
    /// listing alerts and creating one are not the same activity.
    #[test]
    fn names_the_second_level_too() {
        assert_eq!(
            path_of(["longbridge", "alert", "add", "TSLA.US", "--price", "200"]),
            "alert add"
        );
        assert_eq!(
            path_of(["longbridge", "profit-analysis", "detail", "700.HK"]),
            "profit-analysis detail"
        );
    }

    /// A group used without a subcommand is its own case, not a missing name.
    #[test]
    fn a_bare_group_is_just_the_group() {
        assert_eq!(path_of(["longbridge", "alert"]), "alert");
    }

    /// A global option's value is a bare argument too. Scanning `argv` for the
    /// first bare word would report `zh` as the command.
    #[test]
    fn a_global_options_value_is_not_the_command() {
        assert_eq!(
            path_of(["longbridge", "--lang", "zh", "quote", "700.HK"]),
            "quote"
        );
    }

    /// An id typed without `detail` is an argument value, never part of the
    /// reported command name.
    #[test]
    fn a_stray_id_is_not_the_command() {
        assert_eq!(path_of(["longbridge", "deposits", "2275166"]), "deposits");
        assert_eq!(
            path_of(["longbridge", "deposits", "detail", "2275166"]),
            "deposits detail"
        );
    }

    /// Nothing to report when nothing was run: `longbridge` alone prints help.
    #[test]
    fn no_subcommand_is_empty() {
        assert_eq!(path_of(["longbridge"]), "");
    }
}

#[cfg(test)]
mod error_guidance_tests {
    use super::{http_openapi_guidance, is_option_quote_command, option_quote_permission_guidance};

    #[test]
    fn detects_option_quote_command() {
        assert!(is_option_quote_command([
            "longbridge",
            "--format",
            "json",
            "option",
            "quote",
            "AAPL260722C320000.US",
        ]));
    }

    #[test]
    fn ignores_other_quote_commands() {
        assert!(!is_option_quote_command(
            ["longbridge", "quote", "AAPL.US",]
        ));
        assert!(!is_option_quote_command([
            "longbridge",
            "option",
            "chain",
            "AAPL.US",
        ]));
    }

    /// A renamed command's note rides in `hints` only for JSON output; table
    /// output printed it as a warning before the call.
    #[test]
    fn a_renamed_command_carries_its_new_name_in_json_hints() {
        let err = anyhow::anyhow!("boom");
        let json = super::cli_error_report(&err, &crate::cli::OutputFormat::Json, "deposit-detail");
        assert!(
            json.hints
                .iter()
                .any(|h| h.contains("`longbridge deposits detail <ID>`")),
            "{:?}",
            json.hints
        );
        let table =
            super::cli_error_report(&err, &crate::cli::OutputFormat::Pretty, "deposit-detail");
        assert!(table.hints.is_empty(), "{:?}", table.hints);
        let other =
            super::cli_error_report(&err, &crate::cli::OutputFormat::Json, "deposits detail");
        assert!(other.hints.is_empty(), "{:?}", other.hints);
    }

    #[test]
    fn error_report_carries_code_trace_and_hints() {
        use longbridge::httpclient::HttpClientError;
        let err = anyhow::Error::from(longbridge::Error::from(HttpClientError::OpenApi {
            code: 403_308,
            message: "Target API's scope is not in authorized scopes".to_owned(),
            trace_id: "abc".to_owned(),
        }));
        let report = super::error_report(&err, "portfolio");
        assert_eq!(report.code, Some(403_308));
        assert_eq!(report.trace_id.as_deref(), Some("abc"));
        assert!(report.headline.starts_with("API error (code 403308)"));
        assert_eq!(report.hints.len(), 1);

        // Errors without API detail still report a message and no code.
        let report = super::error_report(&anyhow::anyhow!("boom"), "quote");
        assert_eq!(report.code, None);
        assert_eq!(report.message, "boom");
    }

    fn invalid_symbol_error() -> anyhow::Error {
        use longbridge::httpclient::HttpClientError;
        anyhow::Error::from(longbridge::Error::from(HttpClientError::OpenApi {
            code: 301_600,
            message: "invalid symbol".to_owned(),
            trace_id: "t1".to_owned(),
        }))
        .context(crate::cli::quote::SymbolHint(
            crate::cli::quote::SymbolIssue {
                symbol: "DJI.US".to_owned(),
                status: "suggest",
                suggestions: vec![".DJI.US".to_owned()],
                message: "no data for \"DJI.US\". Did you mean \".DJI.US\"?".to_owned(),
            },
        ))
    }

    #[test]
    fn table_errors_keep_their_layout() {
        let report = super::error_report(&invalid_symbol_error(), "kline");
        assert_eq!(
            super::render_error(&report, &crate::cli::OutputFormat::Pretty),
            "Error: API error (code 301600): invalid symbol\n  trace_id: t1\n\n\
             Hint: no data for \"DJI.US\". Did you mean \".DJI.US\"?"
        );
    }

    #[test]
    fn json_errors_carry_structured_symbols() {
        let report = super::error_report(&invalid_symbol_error(), "kline");
        let json: serde_json::Value = serde_json::from_str(&super::render_error(
            &report,
            &crate::cli::OutputFormat::Json,
        ))
        .unwrap();
        let error = &json["error"];
        assert_eq!(error["code"], 301_600);
        assert_eq!(error["trace_id"], "t1");
        // The symbol hint is structured, not a prefixed string in `hints`.
        assert_eq!(error["hints"], serde_json::json!([]));
        assert_eq!(error["symbols"][0]["symbol"], "DJI.US");
        assert_eq!(error["symbols"][0]["status"], "suggest");
        assert_eq!(error["symbols"][0]["suggestions"][0], ".DJI.US");
    }

    #[test]
    fn batch_symbol_errors_are_structured_and_not_repeated() {
        use crate::cli::quote::{SymbolIssue, UnresolvedSymbols};
        let issue = |symbol: &str, status| SymbolIssue {
            symbol: symbol.to_owned(),
            status,
            suggestions: Vec::new(),
            message: format!("{symbol} {status}"),
        };
        let err = anyhow::Error::from(UnresolvedSymbols(vec![
            issue("TESLA.US", "unknown"),
            issue("TSLA.US", "no_data"),
        ]));
        let report = super::error_report(&err, "quote");

        let table = super::render_error(&report, &crate::cli::OutputFormat::Pretty);
        assert_eq!(table, "Error: TESLA.US unknown\nTSLA.US no_data");

        let json: serde_json::Value = serde_json::from_str(&super::render_error(
            &report,
            &crate::cli::OutputFormat::Json,
        ))
        .unwrap();
        let statuses: Vec<&str> = json["error"]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["status"].as_str().unwrap())
            .collect();
        assert_eq!(statuses, ["unknown", "no_data"]);
        assert_eq!(json["error"]["code"], serde_json::Value::Null);
    }

    #[test]
    fn scope_errors_explain_how_to_grant_the_scope() {
        let trading = super::scope_guidance(403_308, "portfolio").expect("403308 yields guidance");
        assert!(trading.contains("longbridge auth login"), "{trading}");
        assert!(trading.contains("Account & Positions"), "{trading}");

        // A watchlist command is missing the Watchlist scope, not a trading one.
        let watchlist = super::scope_guidance(403_308, "watchlist pin").unwrap();
        assert!(watchlist.contains("Watchlist"), "{watchlist}");
        assert!(!watchlist.contains("securities account"), "{watchlist}");

        assert!(super::scope_guidance(403_201, "portfolio").is_none());
        assert!(super::scope_guidance(0, "portfolio").is_none());
    }

    #[test]
    fn http_openapi_branch_keeps_opra_guidance() {
        // The HTTP `OpenApi` error carries the code as i32; the HTTP branch must
        // surface the same OPRA guidance the WS branch does for option quote.
        let guidance = http_openapi_guidance(
            301_604,
            ["longbridge", "option", "quote", "AAPL260722C320000.US"],
        )
        .expect("http option-quote 301604 should yield OPRA guidance");
        assert!(guidance.contains("OPRA US Options"));
    }

    #[test]
    fn http_openapi_branch_no_guidance_for_other_cases() {
        // Different code, non-option command, and a negative/garbage code must
        // not produce guidance (and must not panic on the i32→u64 conversion).
        assert!(http_openapi_guidance(301_604, ["longbridge", "quote", "AAPL.US"]).is_none());
        assert!(
            http_openapi_guidance(500, ["longbridge", "option", "quote", "X.US"]).is_none(),
            "a 500 must not be mistaken for the permission code"
        );
        assert!(http_openapi_guidance(-1, ["longbridge", "option", "quote", "X.US"]).is_none());
    }

    #[test]
    fn guides_option_quote_access_errors() {
        let guidance = option_quote_permission_guidance(
            301_604,
            ["longbridge", "option", "quote", "AAPL260722C320000.US"],
        )
        .expect("permission guidance");

        assert!(guidance.contains("OPRA US Options"));
        assert!(guidance.contains("https://open.longbridge.com/pricing/"));
        assert!(guidance.contains("longbridge auth status"));
    }

    #[test]
    fn does_not_guide_unrelated_errors() {
        assert!(option_quote_permission_guidance(
            301_600,
            ["longbridge", "option", "quote", "INVALID.US"],
        )
        .is_none());
        assert!(
            option_quote_permission_guidance(301_604, ["longbridge", "quote", "AAPL.US"],)
                .is_none()
        );
    }
}
