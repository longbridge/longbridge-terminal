use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};

pub mod agent;
pub mod api;
pub mod asset;
pub mod atm;
pub mod atm_shape;
pub mod auth;
pub mod check;
pub mod completion;
pub mod dca;
pub mod fund;
pub mod fundamental;
pub mod grid;
pub mod init;
pub mod insider_trades;
pub mod investors;
pub mod ipo;
pub mod my_quote;
pub mod news;
pub mod output;
pub mod quant_render;
pub mod quote;
pub mod quote_http;
pub mod reward;
pub mod reward_shape;
pub mod run_script;
pub mod schema;
pub mod screener;
pub mod search;
pub mod sec_edgar;
pub mod serve;
pub mod sharelist;
pub mod signal;
pub mod statement;
pub mod topic;
pub mod trade;
pub mod us_asset;
pub mod us_shape;
pub mod watchlist;

#[derive(ValueEnum, Clone, Default, Debug)]
pub enum OutputFormat {
    #[default]
    #[value(name = "table", alias = "pretty")]
    Pretty,
    Json,
}

#[derive(Parser)]
#[command(name = "longbridge")]
#[command(about = "\
AI-native CLI for the Longbridge trading platform — real-time market data, portfolio, and trading.\n\n\
Symbol e.g.: TSLA.US 700.HK D05.SG 600519.SH 000568.SZ .VIX.US BTCUSD.HAS ETHBTC.HAS")]
#[command(long_about = "\
AI-native CLI for the Longbridge trading platform — real-time market data, portfolio, and trading.\n\n\
Symbol format: <CODE>.<MARKET>\n\
  TSLA.US      United States (US)\n\
  700.HK       Hong Kong (HK)\n\
  D05.SG       Singapore (SG)\n\
  600519.SH    China A-share Shanghai (SH)\n\
  000568.SZ    China A-share Shenzhen (SZ)\n\
  .VIX.US      Index (US)\n\
  BTCUSD.HAS   Crypto — Longbridge-specific suffix (.HAS); not available to all accounts\n\
  ETHBTC.HAS   Crypto pair (e.g. ETH priced in BTC)\n\n\
Note: crypto symbols use the .HAS suffix (Longbridge-specific). If a .HAS symbol returns no\n\
data, crypto market access may not be enabled for this account — the data exists but is\n\
restricted by account type.\n\n\
Authentication: run `longbridge auth login` once; the token is stored at \
~/.longbridge/openapi/tokens/<client_id> and reused automatically by all commands.\n\n\
Use --format json on any command for machine-readable output suitable for AI agents:\n\
  longbridge quote TSLA.US --format json\n\
  longbridge positions --format json | jq '.[] | {symbol, quantity}'\n\n\
Use `longbridge tui` to launch the interactive full-screen terminal UI.")]
#[command(version)]
#[command(
    after_help = "Each command has two help levels:\n  longbridge <command> -h       brief summary (options only)\n  longbridge <command> --help   full detail: constraints, rate limits, return fields, examples"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Output format: 'pretty' for human-readable, 'json' for AI agents and scripting
    #[arg(long, global = true, default_value = "pretty")]
    pub format: OutputFormat,

    /// Print verbose request info (host, elapsed) to stderr, prefixed with `*` like curl -v
    #[arg(long, short = 'v', global = true)]
    pub verbose: bool,

    /// Language for content fetched from longbridge.com: zh-CN or en.
    /// Defaults to system LANG env var, then en.
    #[arg(long, global = true)]
    pub lang: Option<String>,

    /// Show response fields for this command and exit
    #[arg(long, global = true)]
    pub schema: bool,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Authenticate or clear credentials
    ///
    /// Token is stored at `~/.longbridge/openapi/tokens/<client_id>` and shared with the TUI.
    Auth {
        #[command(subcommand)]
        cmd: AuthCmd,
    },

    /// Set an invite code for affiliate tracking
    ///
    /// Stores the given invite code locally. The code is sent during OAuth authorization
    /// so the server can associate the user with the referral channel (e.g. a KOL campaign).
    /// It is also included as a header in subsequent API requests.
    /// Example: longbridge init KOL-ABC123
    Init {
        /// Invite code provided by the referral channel
        invite_code: String,
    },

    /// Check token validity, and API connectivity
    ///
    /// Shows token status, and latency to both Global and CN API endpoints.
    /// Detects the access-point region again rather than reading the cache, so
    /// running this also repairs a cached region that no longer matches reality
    /// — after moving between China Mainland and elsewhere, or after turning a
    /// proxy on or off.
    /// Does not require authentication.
    /// Example: longbridge check
    /// Example: longbridge check --format json
    Check,

    /// Update longbridge to the latest version
    ///
    /// Downloads and runs the official install script to replace the current binary.
    /// Example: longbridge update
    /// Example: longbridge update --release-notes
    Update {
        /// Show release notes instead of updating
        #[arg(long)]
        release_notes: bool,
        /// Force update even if already on the latest version
        #[arg(short, long)]
        force: bool,
    },

    /// Launch the interactive full-screen TUI (terminal UI)
    ///
    /// Real-time watchlist, candlestick charts, portfolio view, stock search, Vim-like keybindings.
    /// Example: longbridge tui
    Tui,

    // Backticks render literally in `--help`, so the brand name stays bare here.
    #[allow(clippy::doc_markdown)]
    /// Serve a LongbridgeAI agent over ACP on stdin/stdout
    ///
    /// The process speaks newline-delimited JSON-RPC and is intended to be
    /// launched by an ACP-compatible AI chat client.
    /// Example: longbridge acp
    Acp {
        /// LongbridgeAI agent UID (defaults to the main `chatbot` agent)
        #[arg(long)]
        agent_id: Option<String>,

        /// Alias for top-level commands that ACP clients append to the launch
        /// command (see [`AcpCmd`]).
        #[command(subcommand)]
        cmd: Option<AcpCmd>,
    },

    /// Serve the Longbridge API over JSON-RPC on stdin/stdout, with live quote push
    ///
    /// A stable, long-lived data source for third-party clients — desktop
    /// widgets, bar plugins, dashboards. The process authenticates and opens
    /// the market WebSocket once, then answers newline-delimited JSON-RPC 2.0
    /// requests and pushes real-time updates as server notifications. Clients
    /// need only a JSON parser and a line splitter, no protocol library.
    ///
    /// Results are the raw Longbridge `OpenAPI` payloads, NOT the reshaped
    /// `--format json` output the CLI prints: that output is tuned for AI
    /// consumption and may change, whereas this is an API contract.
    ///
    /// Method surface (call `initialize` for the full list):
    ///   `quote.*` — every `QuoteApi` call, e.g. `quote.quote`,
    ///               `quote.candlesticks`, `quote.watchlist`
    ///   `trade.*` — every `TradeApi` call, e.g. `trade.stock_positions`,
    ///               `trade.account_balance`, `trade.submit_order`
    ///   `api.get` / `api.post` — raw passthrough to any REST endpoint, which
    ///               is how the fundamentals, screener, IPO and news commands
    ///               reach their data
    ///   `quote.subscribe` / `quote.unsubscribe` — live feed, no CLI equivalent
    ///
    /// US accounts: AP-only trade methods return an error naming the US
    /// method to call instead — orders via `trade.us_query_orders` and
    /// `trade.us_order_detail`, assets via `trade.us_asset_overview`,
    /// `trade.us_cash_and_buy_power` and `trade.us_transaction_history`.
    /// `trade.us_order_detail` (`order_id`, digits only) returns the untouched
    /// REST body of `GET /v1/us/orders/{order_id}`, as `api.get` would.
    /// `trade.today_executions` / `trade.history_executions` stay raw: on US
    /// accounts their `side` is `Unknown`; join with `trade.us_query_orders`
    /// (or `trade.us_order_detail`) by `order_id` for the side.
    ///
    /// Order execution is gated: `trade.submit_order`, `trade.cancel_order` and
    /// `trade.replace_order` are DRY RUNS that place nothing unless the params
    /// include `"execute": "<CODE>"`, quoting the code the dry run returned.
    /// Send the request once without it, show the
    /// preview to the user, and resend with the code only after the user has
    /// explicitly confirmed that exact order. `initialize`
    /// advertises the gate under `capabilities.orderExecution`.
    ///
    /// Notifications: `quote.updated`, `quote.depth`, `quote.brokers`,
    /// `quote.trades`.
    ///
    /// Exits when stdin closes, so it cannot outlive the client that spawned it.
    ///
    /// Example: longbridge serve
    /// Example: echo '{"jsonrpc":"2.0","id":1,"method":"quote.watchlist"}' | longbridge serve
    // The protocol and method list are appended to the help rather than kept
    // as a separate `--list-methods` flag: this is the reference someone reads
    // while writing a client, and `-h` is where they will look for it.
    // `after_help` (not `after_long_help`) so the short form carries it too.
    #[command(after_help = crate::cli::serve::method_reference())]
    Serve,

    // Backticks render literally in `--help`, so the brand name stays bare here.
    #[allow(clippy::doc_markdown)]
    /// Chat with LongbridgeAI in a full-screen TUI
    ///
    /// An interactive assistant for markets, quotes, filings, and your
    /// portfolio. Answers stream live; Esc cancels a turn or quits.
    /// Example: longbridge ai
    Ai {
        /// Agent UID to converse with (from `longbridge agent list`); defaults
        /// to the LongbridgeAI assistant
        ///
        /// The default agent's UID is an internal handle, so it is not printed
        /// here — inside the chat, `/agent reset` returns to it by name.
        #[arg(
            long,
            default_value = crate::cli::agent::DEFAULT_AGENT_UID,
            hide_default_value = true
        )]
        agent: String,
    },

    /// Generate shell completion script
    ///
    /// Prints a shell completion script to stdout.
    /// Redirect the output to the appropriate file and reload your shell to enable tab-completion.
    ///
    /// Example (bash):  `longbridge completion bash >> ~/.bash_completion`
    /// Example (zsh):   `longbridge completion zsh  > ~/.zfunc/_longbridge`
    ///                  (add `fpath=(~/.zfunc $fpath)` and `autoload -Uz compinit && compinit` to `~/.zshrc`)
    /// Example (fish):  `longbridge completion fish > ~/.config/fish/completions/longbridge.fish`
    Completion {
        /// Target shell: bash, zsh, fish, elvish, or powershell
        shell: clap_complete::Shell,
    },

    // ── Quote ──────────────────────────────────────────────────────────────────
    /// Real-time quotes for one or more symbols
    ///
    /// Returns: symbol, `last_done`, `prev_close`, open, high, low, volume, turnover, `trade_status`.
    /// Also returns `pre_market_quote`, `post_market_quote`, `overnight_quote` when available (US market only).
    /// In table format an "Extended Hours" section is appended; in JSON these are nested objects.
    /// Example: longbridge quote TSLA.US 700.HK AAPL.US
    /// Example: longbridge quote TSLA.US NVDA.US --format json
    Quote {
        /// Symbols in <CODE>.<MARKET> format, e.g. TSLA.US QQQ.US 700.HK .VIX.US
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Level 2 order book depth (bid/ask ladder)
    ///
    /// Returns up to 10 price levels of asks and bids with price, volume, `order_num`.
    /// Example: longbridge depth TSLA.US
    Depth {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Broker queue at each price level (HK market)
    ///
    /// Returns which broker IDs are present at each ask/bid level.
    /// Useful for understanding institutional order flow.
    /// Example: longbridge brokers 700.HK
    Brokers {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Recent tick-by-tick trades
    ///
    /// Returns: timestamp, price, volume, direction (up/down/neutral), `trade_type`.
    /// Example: longbridge trades TSLA.US --count 50
    Trades {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of trades to return (default: 20, max: 1000)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
    },

    /// Intraday minute-by-minute price and volume lines for today (or a historical date)
    ///
    /// Returns: timestamp, price, volume, turnover, `avg_price`.
    /// Use `--session all` to include pre-market and post-market lines.
    /// Use `--date YYYYMMDD` to fetch a historical day's intraday data.
    /// Example: longbridge intraday TSLA.US
    /// Example: longbridge intraday TSLA.US --session all
    /// Example: longbridge intraday TSLA.US --date 20240115
    Intraday {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Trade session filter: `intraday` (default) | `all` (includes pre/post market)
        #[arg(long, default_value = "intraday")]
        session: String,
        /// Historical date in YYYYMMDD format (omit for today's live data)
        #[arg(long)]
        date: Option<String>,
    },

    /// OHLCV candlestick (K-line) data, or historical date-range candlesticks
    ///
    /// Returns: timestamp, open, high, low, close, volume, turnover.
    /// Periods: 1m  5m  15m  30m  1h  day  week  month  year
    ///   (aliases: minute=1m, hour=1h, d/1d=day, w=week, m/1mo=month, y=year)
    /// Use --session all to include pre/post-market candles (adds a Session column).
    /// Use the `history` subcommand to fetch a specific date range.
    /// Example: longbridge kline TSLA.US --period day --count 100
    /// Example: longbridge kline TSLA.US --period 1h --adjust forward
    /// Example: longbridge kline TSLA.US --period 1m --session all
    /// Example: longbridge kline history TSLA.US --start 2024-01-01 --end 2024-12-31
    /// Example: longbridge kline history 700.HK --period 1m --time "2024-06-03 10:00" --count 30
    Kline {
        /// Symbol in <CODE>.<MARKET> format. Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Candlestick period: 1m 5m 15m 30m 1h day week month year (default: day)
        /// Aliases: minute=1m, hour=1h, d/1d=day, w=week, m/1mo=month, y=year
        #[arg(long, default_value = "day")]
        period: String,
        /// Number of candles to return (default: 100)
        #[arg(long, alias = "limit", default_value = "100")]
        count: usize,
        /// Price adjustment: `none` (default) | `forward`
        #[arg(long, default_value = "none")]
        adjust: String,
        /// Trade session filter: `intraday` (default) | `all` (includes pre/post market)
        #[arg(long, default_value = "intraday")]
        session: String,
        #[command(subcommand)]
        cmd: Option<KlineCmd>,
    },

    /// Static reference info for one or more symbols
    ///
    /// Returns: name, exchange, currency, `lot_size`, `total_shares`, `circulating_shares`, EPS, BPS, dividend.
    /// Example: longbridge static TSLA.US 700.HK
    Static {
        /// One or more symbols in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Calculated financial indexes (PE, PB, DPS rate, turnover rate, etc.)
    ///
    /// Full field list:
    ///
    ///   General:
    ///     `last_done`  `change_value`  `change_rate`  `vol`  `turnover`
    ///     `ytd_change_rate`  `turnover_rate`  `mktcap`  `capital_flow`
    ///     `amplitude`  `volume_ratio`  `pe`  `pb`  `dps_rate`
    ///     `five_day_change_rate`  `ten_day_change_rate`  `half_year_change_rate`
    ///     `five_minutes_change_rate`
    ///
    ///   Options / Warrants:
    ///     `iv`  `delta`  `gamma`  `theta`  `vega`  `rho`
    ///     `oi`  `exp`  `strike`  `upper_strike_price`  `lower_strike_price`
    ///     `outstanding_qty`  `outstanding_ratio`  `premium`  `itm_otm`
    ///     `warrant_delta`  `call_price`  `to_call_price`
    ///     `effective_leverage`  `leverage_ratio`  `conversion_ratio`  `balance_point`
    ///
    /// Example: `longbridge calc-index TSLA.US AAPL.US --fields pe,pb,turnover_rate`
    /// Example: `longbridge calc-index SOXL260619C52000.US --fields delta,iv,oi,exp,strike`
    CalcIndex {
        /// One or more symbols in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
        /// Comma-separated fields to compute. Use --help to see the full field list.
        #[arg(
            long,
            value_delimiter = ',',
            default_value = "pe,pb,dps_rate,turnover_rate,mktcap"
        )]
        fields: Vec<String>,
    },

    /// Intraday capital distribution snapshot, or flow time series with --flow
    ///
    /// Example: longbridge capital TSLA.US
    /// Example: longbridge capital TSLA.US --flow
    Capital {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Show intraday capital flow time series instead of distribution snapshot
        #[arg(long)]
        flow: bool,
    },

    /// Market sentiment temperature index (0–100, higher = more bullish)
    ///
    /// Use --history to get a time series instead of the current snapshot.
    /// Example: longbridge market-temp HK
    /// Example: longbridge market-temp US --history --start 2024-01-01 --end 2024-12-31
    MarketTemp {
        /// Market: HK | US | CN (aliases: SH SZ) | SG  (case-insensitive, default: HK)
        #[arg(default_value = "HK")]
        market: String,
        /// Return historical records instead of current value
        #[arg(long)]
        history: bool,
        /// Start date for history (YYYY-MM-DD). Defaults to 30 days before end if omitted.
        #[arg(long)]
        start: Option<String>,
        /// End date for history (YYYY-MM-DD). Defaults to today if omitted.
        #[arg(long)]
        end: Option<String>,
        /// NOTE: currently unused — the SDK does not expose a granularity parameter.
        #[arg(long, default_value = "daily", hide = true)]
        granularity: String,
    },

    /// Trading session schedule and trading calendar
    ///
    /// Subcommands: session  days
    /// Example: longbridge trading session
    /// Example: longbridge trading days HK --start 2024-01-01 --end 2024-03-31
    Trading {
        #[command(subcommand)]
        cmd: TradingCmd,
    },

    /// List of overnight-eligible securities by market
    ///
    /// Returns securities that can be traded in the overnight session for the given market.
    /// Supported markets: US, HK, CN, SG
    /// Example: longbridge security-list US
    /// Example: longbridge security-list HK --page 2 --count 50
    SecurityList {
        /// Market: US, HK, CN, SG
        #[arg(default_value = "US")]
        market: String,
        /// Page number (1-based)
        #[arg(long, default_value = "1")]
        page: usize,
        /// Records per page
        #[arg(long, alias = "limit", default_value = "50")]
        count: usize,
        /// NOTE: currently unused — the SDK only exposes the Overnight category.
        #[arg(long, default_value = "main", hide = true)]
        category: String,
    },

    /// Market maker (participant) broker IDs and names
    ///
    /// Use these IDs to interpret results from the `brokers` command.
    Participants,

    /// Active real-time WebSocket subscriptions for this session
    ///
    /// Returns: symbol, `sub_types` (quote/depth/trade), subscribed candlestick periods.
    Subscriptions,

    // ── Options & Warrants ──────────────────────────────────────────────────────
    /// Option quotes, option chain, and option volume statistics
    ///
    /// Subcommands: chain  quote  volume
    /// Example: longbridge option quote AAPL240119C190000
    /// Example: longbridge option chain AAPL.US --date 2024-01-19
    /// Example: longbridge option volume AAPL.US
    /// Example: longbridge option volume daily AAPL.US
    Option {
        #[command(subcommand)]
        cmd: OptionCmd,
    },

    /// Warrant quotes, warrant list, and issuer list
    ///
    /// Without subcommand: lists warrants for an underlying symbol.
    /// Subcommands: quote  list  issuers
    /// Example: longbridge warrant 700.HK
    /// Example: longbridge warrant quote 12345.HK
    /// Example: longbridge warrant list 700.HK
    Warrant {
        /// Underlying symbol (e.g. 700.HK). Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        #[command(subcommand)]
        cmd: Option<WarrantCmd>,
    },

    // ── Fundamentals ────────────────────────────────────────────────────────────
    /// Financial statements (income, balance sheet, cash flow) for a symbol
    ///
    /// Behavior adapts to your account's region automatically; you never
    /// pass a region. --kind/--latest apply only to AP accounts.
    ///
    /// Subcommands: snapshot
    /// Example: longbridge financial-report TSLA.US --kind IS --report af
    /// Example: longbridge financial-report TSLA.US --kind BS --format json
    /// Example: longbridge financial-report snapshot AAPL.US
    /// Example: longbridge financial-report snapshot AAPL.US --report qf --year 2024 --period 4
    /// Example: longbridge financial-report key-metrics AAPL.US
    FinancialReport {
        /// Symbol in <CODE>.<MARKET> format, e.g. TSLA.US 700.HK (omit when using a subcommand)
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Statement type: IS (income), BS (balance sheet), CF (cash flow), ALL.
        /// AP accounts only. Ignored for US accounts, which always
        /// return the finn-overview summary (the region is inferred from your account — do not pass it).
        #[arg(long, value_name = "TYPE", default_value = "")]
        kind: String,
        /// Report period: af (annual), saf (semi-annual), q1 (Q1), 3q (3 quarters), qf (quarterly)
        #[arg(long)]
        report: Option<String>,
        /// AP accounts only: fetch the latest financial report summary
        /// instead of the full statement. Not supported for US accounts (the region is
        /// inferred from your account — do not pass it).
        #[arg(long)]
        latest: bool,
        #[command(subcommand)]
        cmd: Option<FinancialReportCmd>,
    },

    /// Business segment revenue breakdown for a symbol
    ///
    /// Without --history: returns the current-period segment composition.
    /// With --history: returns historical segment trends by period and category.
    ///
    /// Example: longbridge business-segments AAPL.US
    /// Example: longbridge business-segments AAPL.US --history --report qf
    BusinessSegments {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Fetch historical segment trends instead of current snapshot
        #[arg(long)]
        history: bool,
        /// Report period for history mode: qf (quarterly) | saf (semi-annual) | af (annual)
        #[arg(long)]
        report: Option<String>,
        /// Segment category filter for history mode
        #[arg(long)]
        cate: Option<String>,
    },

    /// Industry ranking list by market and indicator
    ///
    /// Returns a ranked list of industries. The "Symbol" column contains industry
    /// symbols (e.g. IN00258.US) that can be passed directly to `industry-peers`
    /// to explore the sub-sector hierarchy for that industry.
    ///
    /// Example: longbridge industry-rank --market US
    /// Example: longbridge industry-rank --market HK --indicator market-cap
    /// Example: longbridge industry-rank --market US --indicator revenue --limit 10
    IndustryRank {
        /// Market: US | HK | SG | CN
        #[arg(long)]
        market: IndustryRankMarket,
        /// Ranking indicator (default: leading-gainer)
        #[arg(long, default_value = "leading-gainer")]
        indicator: IndustryRankIndicator,
        /// Display mode: single (default, flat list) | multi (hierarchical)
        #[arg(long, default_value = "single")]
        sort_type: IndustryRankSortType,
        /// Number of results (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Industry peer group tree for an industry symbol
    ///
    /// Returns the hierarchical sub-sector tree for an industry group, with stock
    /// count, daily change, and YTD change at each level.
    ///
    /// Use `industry-rank` to discover industry symbols, then pass one here.
    ///
    /// Example: longbridge industry-peers IN00258.US
    /// Example: longbridge industry-peers IN20337.HK
    IndustryPeers {
        /// Industry symbol from `industry-rank`, e.g. IN00258.US
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Market override (default: inferred from symbol suffix)
        #[arg(long)]
        market: Option<String>,
    },

    /// Institution rating overview and target price summary
    ///
    /// Without a subcommand: returns rating distribution (Strong Buy / Buy / Hold /
    /// Underperform / Sell) and the current average target price.
    /// Subcommands: detail
    /// Example: longbridge institution-rating TSLA.US
    /// Example: longbridge institution-rating detail TSLA.US
    /// Example: longbridge institution-rating TSLA.US --views
    /// Example: longbridge institution-rating TSLA.US --format json
    InstitutionRating {
        /// Symbol in <CODE>.<MARKET> format. Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        #[command(subcommand)]
        cmd: Option<InstitutionRatingCmd>,
        /// Show rating history (target price and rating changes over time)
        #[arg(long)]
        history: bool,
        /// Show monthly buy/hold/sell distribution timeline instead of latest snapshot
        #[arg(long)]
        views: bool,
        /// Show industry-wide rating ranking instead of per-symbol summary
        #[arg(long)]
        industry_rank: bool,
        /// Page number for --industry-rank results (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Number of records to show (default: 20); applies to --history and --industry-rank
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Dividend history and distribution details for a symbol
    ///
    /// Example: longbridge dividend AAPL.US
    /// Example: longbridge dividend AAPL.US --page 2
    /// Example: longbridge dividend AAPL.US --year 2025
    /// Example: longbridge dividend detail AAPL.US
    Dividend {
        /// Symbol in <CODE>.<MARKET> format (omit when using a subcommand)
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Filter by year (e.g. 2025)
        #[arg(long)]
        year: Option<u32>,
        #[command(subcommand)]
        cmd: Option<DividendCmd>,
    },

    /// EPS forecasts and analyst consensus estimates for a symbol
    ///
    /// Example: longbridge forecast-eps TSLA.US
    /// Example: longbridge forecast-eps TSLA.US --format json
    ForecastEps {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Financial consensus detail for a symbol
    ///
    /// Example: longbridge consensus TSLA.US
    /// Example: longbridge consensus TSLA.US --format json
    Consensus {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// US accounts only: ETF document list (prospectus, annual report, etc.)
    ///
    /// Example: longbridge etf-docs SPY.US
    /// Example: longbridge etf-docs QQQ.US --limit 5 --format json
    EtfDocs {
        /// ETF symbol in <CODE>.US format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Maximum number of documents to return (default: 10)
        #[arg(long, default_value = "10")]
        limit: u32,
    },

    /// Macroeconomic data by indicator: list all supported indicators or query historical data
    ///
    /// The indicator-dimension counterpart of `finance-calendar macrodata` (which is
    /// release-time-dimension): same underlying data, organized by indicator instead of by date.
    ///
    /// Without a code, lists all available indicators (name, category, country, periodicity).
    /// With a code (from the list output), returns historical releases with actual / forecast / previous values.
    ///
    /// Results are paginated (20 per page; use --page / --limit). Names and descriptions
    /// follow the global --lang flag (zh-CN / zh-HK / en).
    ///
    /// Example: longbridge macrodata
    /// Example: longbridge macrodata --keyword CPI
    /// Example: longbridge macrodata --keyword CPI --country US
    /// Example: longbridge macrodata --page 2
    /// Example: longbridge --lang en macrodata US00175
    /// Example: longbridge macrodata US00175 --start 2024-01-01 --end 2024-12-31
    /// Example: longbridge macrodata US00175 --limit 12 --format json
    #[command(name = "macrodata")]
    Macroeconomic {
        /// Indicator code (from `longbridge macrodata` list output). Omit to list all indicators.
        code: Option<String>,
        /// Filter by country (list only).
        /// Values: HK, CN, US, EU, JP, SG
        #[arg(long, value_name = "COUNTRY")]
        country: Option<String>,
        /// Search by keyword in indicator name (list only)
        #[arg(long)]
        keyword: Option<String>,
        /// Filter start date for historical data (YYYY-MM-DD)
        #[arg(long)]
        start: Option<String>,
        /// Filter end date for historical data (YYYY-MM-DD)
        #[arg(long)]
        end: Option<String>,
        /// Records per page (default: 20). Applies to both the indicator list and history.
        #[arg(long, default_value = "20")]
        limit: u32,
        /// Page number, 1-based.
        #[arg(long, default_value = "1")]
        page: u32,
    },

    /// Finance calendar: upcoming events by category
    ///
    /// Example: longbridge finance-calendar report
    /// Example: longbridge finance-calendar report --filter watchlist --market US
    /// Example: longbridge finance-calendar dividend --filter positions
    /// Example: longbridge finance-calendar macrodata --star 3
    FinanceCalendar {
        #[command(subcommand)]
        cmd: FinanceCalendarCmd,
    },

    /// Valuation analysis: P/E, P/B, P/S, dividend yield, and peer comparison
    ///
    /// Behavior adapts to your account's region automatically; you never
    /// pass a region. --history/--indicator/--range apply only to AP accounts.
    ///
    /// Default: current metrics + 5-year range + peer comparison.
    /// With --history: returns historical valuation time series (default indicator: pe).
    /// In history output, high/low are the upper/lower bounds of the fair-value band,
    /// not the period's max/min (the series can rise above high or fall below low).
    /// Example: longbridge valuation TSLA.US
    /// Example: longbridge valuation TSLA.US --history
    /// Example: longbridge valuation TSLA.US --history --indicator pb --range 5
    /// Example: longbridge valuation TSLA.US --format json
    Valuation {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// AP accounts only: show historical valuation time series
        /// instead of current snapshot. Not supported for US accounts (the region is
        /// inferred from your account — do not pass it).
        #[arg(long)]
        history: bool,
        /// Valuation indicator for history mode (AP accounts only):
        /// `pe` | `pb` | `ps` | `dvd_yld`. Not supported for US accounts.
        #[arg(long)]
        indicator: Option<String>,
        /// Historical range in years (history mode, AP accounts only,
        /// default: 1): 1 | 3 | 5 | 10. Not supported for US accounts.
        #[arg(long)]
        range: Option<String>,
    },

    // ── Signals & Catalysts ─────────────────────────────────────────────────────
    /// List strategy signals
    ///
    /// A signal is a strategy's take on a security, triggered by a catalyst: it
    /// carries a headline, a summary, an outlook and conservative / benchmark /
    /// optimistic target prices.
    /// Not available for Longbridge Hong Kong accounts.
    /// Example: longbridge signals --limit 10
    /// Example: longbridge signals --symbol 700.HK
    /// Example: longbridge signals --catalyst-type News --start 2026-08-01
    Signals {
        /// Filter by symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol, long, value_name = "SYMBOL")]
        symbol: Option<String>,
        /// Filter by strategy id, e.g. buffett-value
        #[arg(long, value_name = "ID")]
        strategy_id: Option<String>,
        /// Filter by strategy name
        #[arg(long, value_name = "NAME")]
        strategy: Option<String>,
        /// Filter by the name of the factor that triggered the signal
        ///
        /// Takes a factor name such as `EARNINGS_RELEASED` or `macd_12_26_9` —
        /// not the prose shown in the catalyst column, which will match
        /// nothing.
        #[arg(long, value_name = "NAME")]
        catalyst: Option<String>,
        /// Filter by the triggering fact's type: News, Fundamental or Technical
        #[arg(long, value_name = "TYPE")]
        catalyst_type: Option<String>,
        /// Only signals created at or after this date/time
        #[arg(long, value_name = "DATE")]
        start: Option<String>,
        /// Only signals created at or before this date/time
        #[arg(long, value_name = "DATE")]
        end: Option<String>,
        /// Maximum number of signals to return (default 20)
        #[arg(long)]
        limit: Option<i32>,
        /// Number of signals to skip, for paging
        #[arg(long)]
        offset: Option<i32>,
    },

    /// Show one signal, including the strategy analysis behind it
    ///
    /// Get the id from `longbridge signals`. Use `--format json` for the full
    /// analysis: fit scores, valuation scenarios and evidence sources.
    /// Not available for Longbridge Hong Kong accounts.
    /// Example: longbridge signal `sign_992_1a00c9425c3_48ab`
    Signal {
        /// Signal id, e.g. `sign_992_1a00c9425c3_48ab`
        signal_id: String,
    },

    /// List the fact (catalyst) events for a security
    ///
    /// Facts are what strategies react to — anomaly detections, factor readings,
    /// data sources and a plain-language summary. A signal names the fact that
    /// triggered it in `key_fact_id`.
    /// Example: longbridge facts AAPL.US
    /// Example: longbridge facts 700.HK --begin 2026-07-01 --limit 20
    Facts {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Only facts occurring at or after this date/time
        #[arg(long, value_name = "DATE")]
        begin: Option<String>,
        /// Only facts occurring at or before this date/time
        #[arg(long, value_name = "DATE")]
        end: Option<String>,
        /// Maximum number of facts to return (default 100)
        #[arg(long)]
        limit: Option<i32>,
    },

    // ── News ────────────────────────────────────────────────────────────────────
    /// Latest news articles for a symbol, or fetch full article content
    ///
    /// Without subcommand: lists news articles for a symbol.
    /// Subcommands: detail  search
    /// Returns: id, title, `published_at`, likes, comments.
    /// Example: longbridge news TSLA.US
    /// Example: longbridge news TSLA.US --count 5
    /// Example: longbridge news detail 12345678
    /// Example: longbridge news search "AI stocks"
    News {
        /// Symbol in <CODE>.<MARKET> format (e.g. TSLA.US 700.HK). Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Maximum number of articles to show (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
        #[command(subcommand)]
        cmd: Option<NewsCmd>,
    },

    /// Regulatory filings for a symbol, or list/fetch filing content
    ///
    /// Without subcommand: lists filings for a symbol.
    /// Subcommands: list  detail
    /// Example: longbridge filing AAPL.US
    /// Example: longbridge filing list AAPL.US
    /// Example: longbridge filing detail AAPL.US 580265529766123777
    Filing {
        /// Symbol in <CODE>.<MARKET> format (e.g. AAPL.US 700.HK). Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Maximum number of filings to show (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
        #[command(subcommand)]
        cmd: Option<FilingCmd>,
    },

    /// Community discussion topics
    ///
    /// Without subcommand: lists topics for a symbol.
    /// Subcommands: list  detail  mine  create  replies  create-reply  search
    /// Example: longbridge topic TSLA.US
    /// Example: longbridge topic list TSLA.US
    /// Example: longbridge topic detail 6993508780031016960
    /// Example: longbridge topic create --body "Bullish on TSLA today"
    /// Example: longbridge topic search TSLA
    Topic {
        /// Symbol in <CODE>.<MARKET> format (e.g. TSLA.US 700.HK). Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Maximum number of topics to show (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
        #[command(subcommand)]
        cmd: Option<TopicCmd>,
    },

    // ── Watchlist ───────────────────────────────────────────────────────────────
    /// List watchlist groups, or create/update/delete a group
    ///
    /// Without a subcommand, lists all groups and their securities.
    /// Subcommands: create  update  delete
    /// Example: longbridge watchlist
    /// Example: longbridge watchlist create "My Portfolio"
    /// Example: longbridge watchlist update 123 --add TSLA.US --add AAPL.US
    Watchlist {
        #[command(subcommand)]
        cmd: Option<WatchlistCmd>,
    },

    // ── Statement ──────────────────────────────────────────────────────────────
    /// Download and export account statements (daily/monthly)
    ///
    /// Without a subcommand, lists available statements (equivalent to `statement list`).
    ///
    /// Statements issued from 2024-08 onward are JSON and export as sections.
    /// Earlier statements exist only as password-protected PDFs; `statement list`
    /// fills those periods in from the PDF list and `statement export` saves the
    /// PDF and prints the password rule (last 4 digits of the mobile number +
    /// last 4 characters of the account-opening ID).
    ///
    /// Example: longbridge statement
    /// Example: longbridge statement --type monthly
    /// Example: longbridge statement export --file-key KEY --section `equity_holdings`
    Statement {
        /// Statement type: daily (default) | monthly
        #[arg(long = "type", default_value = "daily")]
        statement_type: String,
        /// Start date (YYYY-MM-DD, e.g. 2026-01-21). Defaults to 30 days ago.
        #[arg(long)]
        start_date: Option<String>,
        /// Number of records to return. Defaults to 30 for daily, 12 for monthly.
        #[arg(long)]
        limit: Option<i32>,
        #[command(subcommand)]
        cmd: Option<StatementCmd>,
    },

    // ── Trade ───────────────────────────────────────────────────────────────────
    /// Order management: list, detail, buy, sell, cancel, replace, executions
    ///
    /// Behavior adapts to your account's region automatically; you never
    /// pass a region. --action/--page/--limit apply only to US accounts.
    /// `--format json` has the same keys on both: `order_id`, symbol, side, `order_type`,
    /// status, quantity, price, `executed_quantity`, `executed_price`, `created_at`; US rows
    /// add US-only extras (see `--schema`). US lists are paged: when more orders exist past
    /// the requested page, a note with the total is printed to stderr (never into the JSON).
    /// Tell regions apart with `check --format json` (`dc_region`).
    ///
    /// Without a subcommand, lists today's orders (or historical with --history).
    /// Example: longbridge order
    /// Example: longbridge order --history --start 2024-01-01 --symbol TSLA.US
    /// Example: longbridge order detail 701276261045858304
    /// Example: longbridge order buy TSLA.US 100 --price 250.00
    /// Example: longbridge order sell TSLA.US 100 --price 260.00
    /// Example: longbridge order cancel 701276261045858304
    /// Example: longbridge order replace 701276261045858304 --qty 200 --price 255.00
    /// Example: longbridge order executions --history --start 2024-01-01
    Order {
        /// Return historical orders instead of today's (list mode only)
        #[arg(long)]
        history: bool,
        /// Filter start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: Option<String>,
        /// Filter end date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: Option<String>,
        /// Filter by symbol (e.g. TSLA.US)
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
        /// US accounts only: filter by direction (buy | sell). Ignored for AP accounts (the region is inferred from your account — do not pass it).
        #[arg(long, value_name = "DIRECTION")]
        action: Option<String>,
        /// US accounts only: page number (default: 1). Ignored for AP accounts (the region is inferred from your account — do not pass it).
        #[arg(long, default_value = "1")]
        page: u32,
        /// US accounts only: page size (default: 20). Ignored for AP accounts (the region is inferred from your account — do not pass it).
        #[arg(long, default_value = "20")]
        limit: u32,
        #[command(subcommand)]
        cmd: Option<OrderCmd>,
    },

    /// Account asset overview — net assets, cash, buy power, margins, and per-currency breakdown
    ///
    /// Returns: currency, `net_assets`, `total_cash`, `buy_power`, `max_finance_amount`,
    /// `remaining_finance_amount`, `init_margin`, `maintenance_margin`, `margin_call`, `risk_level`,
    /// and a `cash_infos` array with per-currency available/frozen/settling/withdrawable amounts.
    /// US accounts: same array shape with one element; mapped fields only (`net_assets` =
    /// margin NLV, absent when the account reports no net liquidation value; `buy_power` =
    /// cash buying power; `maintenance_margin` = MMR), no finance/margin-call/risk fields,
    /// buying power and margin status under `us`.
    /// Behavior adapts to your account's region automatically; you never pass a region.
    /// Example: longbridge assets
    /// Example: longbridge assets --currency HKD
    Assets {
        /// Filter by currency (e.g. USD HKD CNY SGD)
        #[arg(long, default_value = "USD")]
        currency: Option<String>,
    },

    /// Cash flow records (deposits, withdrawals, dividends, settlements)
    ///
    /// Returns: `flow_name`, symbol, `business_type`, balance, currency, `business_time`, description.
    /// US accounts: same keys from the account transaction history (all pages in range),
    /// with a signed `balance`, plus `direction` (In/Out; from the quantity sign when the
    /// amount is 0, e.g. crypto transfers) and `biz_code`; no `business_type`.
    /// Defaults to last 30 days if no dates provided.
    /// Example: longbridge cash-flow --start 2024-01-01 --end 2024-03-31
    CashFlow {
        /// Start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339), defaults to 30 days ago
        #[arg(long)]
        start: Option<String>,
        /// End date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339), defaults to today
        #[arg(long)]
        end: Option<String>,
    },

    /// Portfolio overview — total assets, P/L, intraday P/L, holdings, and cash breakdown
    ///
    /// Fetches live quotes, FX rates, and account balance concurrently, then
    /// computes all P/L figures in USD.
    ///
    /// Returns: overview (`total_asset`, `market_cap`, `total_cash`, `total_pl`, `total_today_pl`,
    /// `margin_call`, `risk_level`, `credit_limit`, currency), holdings table, and cash balances.
    /// US accounts: same keys where a US source exists (overview `total_asset` = margin NLV,
    /// absent when the account reports no net liquidation value, and `total_cash`; holdings;
    /// cash balances), no `market_accounts`, US-only data under `us`.
    ///
    /// Without subcommand: shows full portfolio overview.
    /// Subcommands: short-margin
    /// Example: longbridge portfolio
    /// Example: longbridge portfolio short-margin
    Portfolio {
        #[command(subcommand)]
        cmd: Option<PortfolioCmd>,
    },

    /// Current stock (equity) positions across all sub-accounts
    ///
    /// Behavior adapts to your account's region automatically; you never
    /// pass a region.
    ///
    /// Returns: symbol, name, quantity, available, `cost_price`, currency, market.
    /// US accounts: same array, stock/option/crypto rows together (`asset_type`), no
    /// `available`, plus US quote/P&L fields.
    /// Example: longbridge positions --format json
    Positions,

    /// Current fund (mutual fund) positions across all sub-accounts
    ///
    /// Returns: `counter_id`, name, `current_net_asset_value`, `cost_net_asset_value`, currency, `holding_units`.
    /// Not available for US accounts.
    FundPositions,

    /// Fund (mutual fund) channel — catalog, NAV, holdings, positions, orders, trading
    ///
    /// A full binding of the Longbridge fund `OpenAPI`. Funds are addressed by
    /// their `counter_id` (e.g. UT/FD/HK0000384492), passed as a positional
    /// argument. Order-placing subcommands (`submit-order`, `cancel-order`) ask
    /// for confirmation unless `--yes` is given.
    ///
    /// Example: longbridge fund hot
    /// Example: longbridge fund detail UT/FD/HK0000384492
    /// Example: longbridge fund nav UT/FD/HK0000384492 --format json
    /// Example: longbridge fund orders
    /// Example: longbridge fund submit-order UT/FD/KYG3861F1019 --action buy --currency USD --amount 100 --yes
    Fund {
        #[command(subcommand)]
        cmd: fund::FundCommands,
    },

    /// Margin ratio requirements for a symbol
    ///
    /// Returns: `im_factor` (initial), `mm_factor` (maintenance), `fm_factor` (forced liquidation).
    /// Not available for US accounts.
    /// Example: longbridge margin-ratio TSLA.US
    MarginRatio {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Risk assessment (suitability) profile of the current member
    ///
    /// Returns: `risk` (risk level of the latest questionnaire), `score`, `risk_assessment_at`,
    /// `pi` (professional investor status code), `pi_end_at`, `approvals` (e.g. car / cka / `risk_audit`),
    /// `deadlines`, `re_authentication`, `strategy_risk_levels`.
    /// Example: longbridge risk-assessment
    RiskAssessment,

    /// Estimate maximum buy or sell quantity given current account balance
    ///
    /// Returns: `cash_max_qty` (cash only), `margin_max_qty` (with margin financing).
    /// Example: longbridge max-qty TSLA.US --side buy --price 250
    MaxQty {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Order side: buy | sell  (case-insensitive, REQUIRED)
        #[arg(long)]
        side: String,
        /// Limit price as a decimal string, e.g. 250.00 (required for LO orders)
        #[arg(long)]
        price: Option<String>,
        /// Order type: LO | MO | ELO | ALO  (case-insensitive, default: LO)
        #[arg(long, default_value = "LO")]
        order_type: String,
    },

    /// Exchange rates for all supported currencies
    ///
    /// Behavior adapts to your account's region automatically (US accounts read the
    /// US exchange-rate table, one row per pair using the `reference` rate, else `am`,
    /// shown as `spec_key`); you never pass a region.
    /// Example: longbridge exchange-rate
    /// Example: longbridge exchange-rate --format json
    ExchangeRate,

    /// Institutional shareholders for a symbol
    ///
    /// Without flags: institution list (change direction, sort).
    /// --top: Top20 major shareholders across multiple periods (includes individuals and insiders).
    /// --object-id: Holding history and trade detail for a specific shareholder (use `object_id` from --top).
    ///
    /// Example: longbridge shareholder AAPL.US
    /// Example: longbridge shareholder AAPL.US --top
    /// Example: longbridge shareholder AAPL.US --object-id 1001
    /// Example: longbridge shareholder AAPL.US --range inc --sort owned
    Shareholder {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Show Top20 major shareholders (multi-period, includes individuals and insiders)
        #[arg(long)]
        top: bool,
        /// Show holding and trade detail for a specific shareholder ID (from --top output)
        #[arg(long, value_name = "ID")]
        object_id: Option<i64>,
        /// Filter by change direction: all | inc (increase) | dec (decrease)
        #[arg(long, default_value = "all")]
        range: String,
        /// Sort field: chg (change) | owned (holdings) | time (report date)
        #[arg(long, default_value = "chg")]
        sort: String,
        /// Sort order: desc | asc
        #[arg(long, default_value = "desc")]
        order: String,
        /// Max number of institutions to show (default mode)
        #[arg(long, default_value = "50")]
        count: u32,
        /// Number of reporting periods to show with --top (default: 1 = Latest only)
        #[arg(long, default_value = "1")]
        periods: u32,
    },

    // ── Pending Commands ──────────────────────────────────────────────────────
    /// Company overview (founding date, employees, IPO price, address, etc.)
    ///
    /// Example: longbridge company AAPL.US
    Company {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Company executives and key personnel
    ///
    /// Example: longbridge executive AAPL.US
    Executive {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Industry valuation comparison with peers
    ///
    /// Example: longbridge industry-valuation AAPL.US
    /// Example: longbridge industry-valuation AAPL.US --currency USD
    IndustryValuation {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Currency: USD | HKD | CNY | SGD
        #[arg(long, default_value = "USD")]
        currency: String,
    },

    /// AP accounts only: operating reviews and financial indicators by report period (HK-listed stocks)
    ///
    /// Example: longbridge operating 700.HK
    /// Example: longbridge operating 700.HK --report q1
    Operating {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Report kind filter: af | saf | q1 | q3 (comma-separated for multiple)
        #[arg(long)]
        report: Option<String>,
    },

    /// Corporate actions (splits, dividends, rights, etc.)
    ///
    /// Example: longbridge corp-action 700.HK
    /// Example: longbridge corp-action 700.HK --all
    CorpAction {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Show all records instead of the default 30
        #[arg(long)]
        all: bool,
    },

    /// Investment relations (subsidiary/parent companies)
    ///
    /// Example: longbridge invest-relation 700.HK
    InvestRelation {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Index or ETF constituent stocks
    ///
    /// For an index, lists its member stocks. US index symbols require a leading
    /// dot (e.g. .DJI.US, .SPX.US, .IXIC.US); HK indexes use the plain code (e.g.
    /// HSI.HK). For a US ETF, fetches full holdings from SEC EDGAR (N-PORT) by
    /// default, falling back to the platform asset-allocation summary when SEC
    /// data is unavailable (e.g. UIT funds like SPY, or very new tickers). For
    /// non-US ETFs the platform asset-allocation breakdown is used. --sort/--order
    /// are ignored for ETFs since the data is already weight-ranked.
    ///
    /// Example: longbridge constituent HSI.HK
    /// Example: longbridge constituent .SPX.US --sort market-cap --order asc
    /// Example: longbridge constituent HSI.HK --limit 20 --sort change
    /// Example: longbridge constituent IVV.US --limit 0   (full SEC holdings)
    Constituent {
        /// Index or ETF symbol in <CODE>.<MARKET> format (e.g. HSI.HK, .SPX.US, IVV.US)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of results to return (0 = all, for ETF SEC holdings)
        #[arg(long, default_value = "50")]
        limit: i32,
        /// Sort indicator
        #[arg(long, value_enum, default_value_t = ConstituentSort::Change)]
        sort: ConstituentSort,
        /// Sort order
        #[arg(long, value_enum, default_value_t = ConstituentOrder::Desc)]
        order: ConstituentOrder,
    },

    /// Market open/close status for each exchange
    ///
    /// Example: longbridge market-status
    MarketStatus,

    /// AP accounts only: broker holding positions (HK-listed stocks)
    ///
    /// Currently only supports HK-listed stocks. US and other markets are not available.
    /// Example: longbridge broker-holding 700.HK
    /// Example: longbridge broker-holding detail 700.HK
    /// Example: longbridge broker-holding daily 700.HK --broker B01224
    BrokerHolding {
        /// Symbol in <CODE>.<MARKET> format (omit when using subcommand)
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// Period for top buy/sell: `rct_1`, `rct_5`, `rct_20`, `rct_60`
        #[arg(long, default_value = "rct_1")]
        period: String,
        #[command(subcommand)]
        cmd: Option<BrokerHoldingCmd>,
    },

    /// A/H premium ratio for dual-listed stocks (kline or intraday)
    ///
    /// Only works for HK stocks that are also listed on A-share markets (e.g. 939.HK, 1398.HK).
    /// If the API returns no data, the stock is not dual-listed in A-shares.
    /// Example: longbridge ah-premium 939.HK
    /// Example: longbridge ah-premium intraday 939.HK
    /// Example: longbridge ah-premium 939.HK --kline-type day --count 100
    AhPremium {
        /// Symbol in <CODE>.<MARKET> format (omit when using subcommand)
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        /// K-line type: 1m | 5m | 15m | 30m | 60m | day | week | month | year
        #[arg(long, default_value = "day")]
        kline_type: String,
        /// Number of K-lines to return
        #[arg(long, alias = "limit", default_value = "100")]
        count: i32,
        #[command(subcommand)]
        cmd: Option<AhPremiumCmd>,
    },

    /// Trade statistics (price distribution by volume)
    ///
    /// Example: longbridge trade-stats 700.HK
    TradeStats {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },

    /// Quote anomalies / unusual market movements
    ///
    /// Example: longbridge anomaly --market HK
    /// Example: longbridge anomaly --market US --symbol TSLA.US
    Anomaly {
        /// Market: HK | US | CN | SG
        #[arg(long, default_value = "HK")]
        market: String,
        /// Filter to a specific symbol
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
        /// Number of results (max 100)
        #[arg(long, alias = "limit", default_value = "50")]
        count: i32,
    },

    /// Top stocks with abnormal price movements and correlated news
    ///
    /// When a stock's price fluctuation exceeds its standard deviation over the
    /// past ~20 trading days, it is flagged as an abnormal change. The system
    /// then correlates related news to provide an interpretation of the move.
    ///
    /// Different from `anomaly` (pure technical signals): `top-movers` pairs
    /// each alert with a reason summary, pinned news article, and industry tags.
    ///
    /// Sort: hot (default) | time | change
    ///
    /// Example: longbridge top-movers
    /// Example: longbridge top-movers --market HK
    /// Example: longbridge top-movers --market US --sort time --count 50
    TopMovers {
        /// Market filter: HK | US | CN | SG (omit for all markets)
        #[arg(long)]
        market: Option<String>,
        /// Sort order: hot (default) | time | change
        #[arg(long, default_value = "hot")]
        sort: StockEventSort,
        /// Number of results (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Strategy screener — browse strategies, run filters, view indicator config
    ///
    /// Workflow A — run a saved strategy:
    ///   1. `screener strategies` to list preset strategies and note the ID
    ///   2. `screener run <ID>` to execute it
    ///
    /// Workflow B — custom filter:
    ///   1. `screener indicators` to discover available keys and value ranges
    ///   2. `screener filter KEY:MIN:MAX ... --market HK`
    ///
    /// Example: longbridge screener strategies
    /// Example: longbridge screener run 42
    /// Example: longbridge screener filter pettm:10:50 roe:5: --market HK
    /// Example: longbridge screener indicators
    Screener {
        #[command(subcommand)]
        cmd: ScreenerCmd,
    },

    /// LB popularity ranking lists (热度排行榜)
    ///
    /// Returns stocks ranked by a composite heat score combining trading activity,
    /// media coverage, community discussion, and price volatility.
    ///
    /// Run `rank` without --key to list all available tab keys (e.g. `ib_hot_all-us`).
    /// Then pass a key to `--key` to get the corresponding ranking.
    ///
    /// Example: longbridge rank
    /// Example: longbridge rank --key ib_hot_all-us
    /// Example: longbridge rank --key ib_trade_heat-hk --count 20
    Rank {
        /// Ranking tab key (from `rank` with no --key). Omit to list available keys.
        #[arg(long)]
        key: Option<String>,
        /// Market filter applied when listing (default: US)
        #[arg(long, default_value = "US")]
        market: String,
        /// Number of results (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Multi-stock valuation comparison (price, market cap, PE/PB/PS, ROE, ROA, div yield, and more)
    ///
    /// Without extra symbols: shows the stock alongside server-selected industry peers.
    /// With extra symbols: compares the specified stocks side by side.
    ///
    /// Example: longbridge compare AAPL.US
    /// Example: longbridge compare 9988.HK 700.HK 9999.HK --currency HKD
    Compare {
        /// Base symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Additional symbols to compare (up to 4)
        others: Vec<String>,
        /// Currency: USD | HKD | CNY (default: USD)
        #[arg(long, default_value = "USD")]
        currency: String,
    },

    /// Price alerts (list, add, delete)
    ///
    /// Without subcommand: lists all alerts.
    /// Example: longbridge alert
    /// Example: longbridge alert QQQ.US
    /// Example: longbridge alert add TSLA.US --price 200 --direction rise
    /// Example: longbridge alert delete 486469
    Alert {
        /// Filter by symbol (omit to list all)
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        #[command(subcommand)]
        cmd: Option<AlertCmd>,
    },

    /// Profit & loss analysis
    ///
    /// Without subcommand: shows full account P&L summary (stocks + funds + MMF)
    /// including simple yield and time-weighted return (TWR).
    /// Subcommands: detail  by-market
    /// Example: longbridge profit-analysis
    /// Example: longbridge profit-analysis --start 2026-01-01 --end 2026-04-16
    /// Example: longbridge profit-analysis detail 700.HK
    /// Example: longbridge profit-analysis by-market --market HK
    ProfitAnalysis {
        /// Start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: Option<String>,
        /// End date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: Option<String>,
        #[command(subcommand)]
        cmd: Option<ProfitAnalysisCmd>,
    },

    /// Funds and ETFs that hold a given symbol
    ///
    /// Returns: fund name, ticker, currency, weight (position ratio), and report date.
    /// Pass --count -1 to return all holders.
    /// Example: longbridge fund-holder AAPL.US
    /// Example: longbridge fund-holder AAPL.US --count 20
    /// Example: longbridge fund-holder AAPL.US --format json
    FundHolder {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of results to return (-1 for all)
        #[arg(long, alias = "limit", default_value = "20")]
        count: i32,
    },

    // ── SEC Insider Trades ────────────────────────────────────────────────────
    /// SEC Form 4 insider trades for a US-listed company
    ///
    /// Shows non-derivative transactions (direct stock buys, sells, grants, etc.)
    /// filed by corporate insiders (officers, directors, 10% owners) with the SEC.
    /// Only US-listed equities are supported (data source: SEC EDGAR Form 4).
    ///
    /// Transaction types: BUY (P) | SELL (S) | GRANT (A) | DISP (D) |
    ///   TAX (F) | EXERCISE (M/X) | GIFT (G)
    ///
    /// Example: longbridge insider-trades TSLA.US
    /// Example: longbridge insider-trades AAPL.US --count 40
    /// Example: longbridge insider-trades NVDA.US --format json
    InsiderTrades {
        /// Symbol in <CODE>.<MARKET> format (US market only, e.g. TSLA.US AAPL.US)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of Form 4 filings to fetch (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
    },

    // ── SEC Investors ──────────────────────────────────────────────────────────
    /// View SEC 13F portfolio holdings for institutional investors
    ///
    /// Without arguments: shows live top-50 active fund manager rankings by AUM.
    /// With a CIK: fetches the latest 13F holdings snapshot.
    /// With subcommand 'changes': shows quarter-over-quarter position changes.
    ///
    /// Example: longbridge investors
    /// Example: longbridge investors 0001067983
    /// Example: longbridge investors 1067983 --top 20
    /// Example: longbridge investors changes 1067983
    Investors {
        /// Numeric CIK from SEC EDGAR (omit to see AUM rankings).
        /// Run `longbridge investors` to see the rankings table with CIK column.
        /// Example: 0001067983 or 1067983
        cik: Option<String>,
        /// Number of top holdings to display, sorted by value (default: 50)
        #[arg(long, default_value = "50")]
        top: usize,
        #[command(subcommand)]
        subcmd: Option<InvestorsSubCmd>,
    },

    // ── Recurring Investment ──────────────────────────────────────────────────────
    /// AP accounts only: Recurring Investment — automatically invest a fixed amount at regular intervals
    ///
    /// Create and manage recurring investment plans that execute stock purchases on a daily, weekly,
    /// fortnightly, or monthly schedule. Track trade history, monitor cumulative profit,
    /// and check upcoming trade dates.
    ///
    /// Without a subcommand, lists all recurring investment plans.
    /// Example: longbridge dca
    /// Example: longbridge dca --status Active
    /// Example: longbridge dca --symbol TSLA.US
    /// Example: longbridge dca create AAPL.US --amount 500 --frequency monthly --day-of-month 15
    /// Example: longbridge dca create 700.HK --amount 1000 --frequency weekly --day-of-week mon
    /// Example: longbridge dca pause `<PLAN_ID>`
    /// Example: longbridge dca stop `<PLAN_ID>`
    /// Example: longbridge dca history `<PLAN_ID>`
    /// Example: longbridge dca stats
    /// Example: longbridge dca check AAPL.US 700.HK
    #[command(name = "dca")]
    Dca {
        #[command(subcommand)]
        cmd: Option<DcaCmd>,
        /// Filter plans by status: Active | Suspended | Finished
        #[arg(long)]
        status: Option<String>,
        /// Filter plans by symbol (e.g. AAPL.US)
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20)
        #[arg(long, default_value = "20")]
        limit: u32,
    },

    // ── Grid trading ──────────────────────────────────────────────────────────────
    /// Grid trading: automatically buy low / sell high within a price range
    ///
    /// Places and manages grid strategies that trigger buy/sell orders as the price
    /// moves through a configured range. Without a subcommand, lists grid orders;
    /// pass `--ids` to query specific orders instead.
    ///
    /// Example: longbridge grid
    /// Example: longbridge grid --symbol 700.HK --status Performing
    /// Example: longbridge grid --ids 1271403976985698304 1271409458223800320
    /// Example: longbridge grid submit 700.HK --currency HKD --base-price 300 --upper-price 360 --lower-price 240 --trigger-type percent --trigger-up 2 --trigger-down 2 --quantity 100 --upper-quantity 200 --lower-quantity 100 --order-type GMO --tif gtc
    /// Example: longbridge grid detail 1271403976985698304
    /// Example: longbridge grid cancel 1271403976985698304
    /// Example: longbridge grid info 700.HK
    #[command(name = "grid")]
    Grid {
        #[command(subcommand)]
        cmd: Option<GridCmd>,
        /// Query specific grid orders by ID (lists these instead of filtering).
        /// Mutually exclusive with the filter/sort flags below.
        #[arg(
            long,
            num_args = 1..,
            value_delimiter = ' ',
            conflicts_with_all = ["symbol", "status", "page", "limit", "sort_by", "sort_order"]
        )]
        ids: Vec<String>,
        /// Filter by symbol (e.g. 700.HK)
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
        /// Filter by status: Performing, Suspended, Canceled
        #[arg(long)]
        status: Option<String>,
        /// Page number
        #[arg(long)]
        page: Option<i32>,
        /// Records per page
        #[arg(long)]
        limit: Option<i32>,
        /// Sort field (e.g. `created_at`)
        #[arg(long)]
        sort_by: Option<String>,
        /// Sort order: asc | desc
        #[arg(long)]
        sort_order: Option<String>,
    },

    // ── Short positions ─────────────────────────────────────────────────
    /// Short selling open interest — undisclosed short positions held over time
    ///
    /// Supports US and HK markets; market is inferred from the symbol suffix.
    ///
    /// US: bi-weekly FINRA short interest data (`short_interest`, `rate`, `days_to_cover`, `close`).
    /// HK: daily HKEX disclosed short positions (`open_short_shares`, `balance`, `cost`, `rate`).
    ///
    /// For daily short sale volume (shares sold short each day), use `short-trades`.
    ///
    /// Example: longbridge short-positions AAPL.US
    /// Example: longbridge short-positions 700.HK
    ShortPositions {
        /// Symbol in <CODE>.<MARKET> format (US or HK, e.g. AAPL.US 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of records to return (1–100, default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Daily short sale volume — shares sold short each trading day
    ///
    /// Supports US and HK markets; market is inferred from the symbol suffix.
    ///
    /// US: FINRA/NASDAQ daily short volume (`nus_amount`, `ny_amount`, `total_amount`, `rate`, `close`).
    ///     Data source: NASDAQ + NYSE consolidated short sale reports.
    /// HK: HKEX daily short sale volume (`amount`, `balance`, `total_amount`, `rate`, `close`).
    ///     Data source: HKEX daily short selling disclosure.
    ///
    /// For total open short interest (cumulative undisclosed positions), use `short-positions`.
    ///
    /// Example: longbridge short-trades AAPL.US
    /// Example: longbridge short-trades 700.HK
    ShortTrades {
        /// Symbol in <CODE>.<MARKET> format (US or HK, e.g. AAPL.US 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of records to return (1–100, default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    // ── Sharelist ───────────────────────────────────────────────────────
    /// Sharelist: community stock lists — list, detail, create, delete, and manage stocks
    ///
    /// Without a subcommand, lists the current user's own and subscribed sharelists.
    /// Without a subcommand, lists own and subscribed sharelists.
    /// Example: longbridge sharelist
    /// Example: longbridge sharelist --count 50
    /// Example: longbridge sharelist detail `<ID>`
    /// Example: longbridge sharelist create --name "My Picks"
    /// Example: longbridge sharelist delete `<ID>`
    /// Example: longbridge sharelist add `<ID>` TSLA.US AAPL.US
    /// Example: longbridge sharelist remove `<ID>` TSLA.US
    /// Example: longbridge sharelist sort `<ID>` TSLA.US AAPL.US 700.HK
    /// Example: longbridge sharelist popular --count 10
    Sharelist {
        #[command(subcommand)]
        cmd: Option<SharelistCmd>,
        /// Number of sharelists to return (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    // ── Quant ────────────────────────────────────────────────────────────────
    /// Quantitative analysis: run indicator scripts against K-line data
    ///
    /// Subcommands: run
    /// Example: longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31 --script "..."
    /// Example: cat script.nv | longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31
    Quant {
        #[command(subcommand)]
        cmd: QuantCmd,
    },

    // ── Fundamental (new) ────────────────────────────────────────────────────
    /// Financial statement (income / balance sheet / cash flow) for a symbol
    ///
    /// Example: longbridge financial-statement TSLA.US --kind IS --report af
    /// Example: longbridge financial-statement 700.HK --kind BS --format json
    FinancialStatement {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Statement type: IS (income), BS (balance sheet), CF (cash flow)
        #[arg(long, value_name = "TYPE", default_value = "IS")]
        kind: String,
        /// Report period: af (annual), saf (semi-annual), qf (quarterly), cumul (cumulative)
        #[arg(long, default_value = "af")]
        report: String,
    },

    /// Valuation rank within the stock's industry for a date range
    ///
    /// Example: longbridge valuation-rank TSLA.US --start 20240101 --end 20241231
    ValuationRank {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Start date YYYYMMDD (default: 1 year ago)
        #[arg(long)]
        start: Option<String>,
        /// End date YYYYMMDD (default: today)
        #[arg(long)]
        end: Option<String>,
    },

    // ── Asset (new) ──────────────────────────────────────────────────────────
    // ── ATM (new) ────────────────────────────────────────────────────────────
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List linked bank cards and their review state
    ///
    /// Returns cards[]{id, bank, bank_en, bank_code, account (last 4 digits), account_type,
    /// region, region_name, country, verification (unverified: not verified yet, covering "not
    /// verified" and "reviewed, awaiting a deposit" — a deposit from this card or an eDDA /
    /// bank-securities authorization verifies it; under_review: manual review after binding,
    /// card unusable meanwhile; verified), witness
    /// (not_required/pending/witnessed), binding (binding/bound/failed), review_days (days
    /// since the card was added, only while under_review), bind_tip, remark, created_at,
    /// auth_list[]{flow_id (hk_edda/hk_sdda: eDDA, hk_bank_sec: bank-securities transfer,
    /// hk_fps: FPS), name, currency, authorization (unauthorized/authorized/authorizing/failed),
    /// failure_reason, max_amount, max_amount_unlimited, daily_max_count,
    /// daily_max_count_unlimited, expiry_date, long_term_valid, is_support (true: the bank
    /// supports this flow), doc_reviewing, no_prior_deposit_reviewing}}. For eDDA questions use
    /// `longbridge edda list` alone instead (same upstream call; do not run both). A code with no
    /// known label is shown raw instead: status / witness_state / bind_state on a card, status on
    /// an authorization. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge bank-cards
    #[command(name = "bank-cards")]
    BankCards,

    /// eDDA (electronic direct debit) authorizations of linked bank cards
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge edda list
    /// Example: longbridge edda status --card-id 434810 --currency HKD
    Edda {
        #[command(subcommand)]
        cmd: EddaCmd,
    },

    /// Stock transfer applications: shares moving between another broker and this account
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge stock-transfer in
    /// Example: longbridge stock-transfer out --state 0
    #[command(name = "stock-transfer")]
    StockTransfer {
        #[command(subcommand)]
        cmd: StockTransferCmd,
    },

    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List withdrawal history (newest first), or show one withdrawal with `withdrawals detail <ID>`
    ///
    /// Returns {list[]{id, order_id, created_at, currency, amount (amount applied for), fee
    /// (withdrawal fee; empty or absent on old records), settlement_amount (amount actually paid
    /// out), state, state_label (submitted/processing/rejected/cancelled/remitted/failed/
    /// refunded/approved_awaiting_payout/large_amount_review/awaiting_confirmation/…),
    /// state_description (status text as the app shows it; prefer it when present),
    /// bank_account (last 4 digits; matches cards[].account from bank-cards),
    /// display_bank_account, user_bank_swift_code}, total, has_more (a full page came back;
    /// request the next page)}. For one withdrawal's notes, progress and expected arrival use
    /// `withdrawals detail <ID>`. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge withdrawals
    ///
    /// Example: longbridge withdrawals --page 2 --count 50 --start 2026-01-01
    ///
    /// Example: longbridge withdrawals detail 88
    Withdrawals {
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20, max 50)
        #[arg(long, aliases = ["limit", "size"], default_value = "20")]
        count: u32,
        /// Applied on or after this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        start: Option<String>,
        /// Applied on or before this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        end: Option<String>,
        /// Words after the command that are not a subcommand, e.g. an id without `detail`
        #[arg(hide = true)]
        stray: Vec<String>,
        #[command(subcommand)]
        cmd: Option<WithdrawalsCmd>,
    },

    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List deposit history (newest first), or show one deposit with `deposits detail <ID>`
    ///
    /// Returns {items[]{id, created_at, updated_at, currency, amount (amount the user
    /// notified/applied for), receivable_amount (amount actually received; 0 means not received
    /// yet), state (status text), state_code, state_label
    /// (processing/credited/failed/cancelled/invalidated/rejected), sub_state_code,
    /// bank_operation_type_name (deposit method, e.g. eDDA, FPS, bank transfer), reference_no,
    /// can_cancel, voucher_count (receipts uploaded)}, has_more (a full page came back; request
    /// the next page)}. There is no reliable total count. For why one deposit was rejected or is
    /// held use `deposits detail <ID>`. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge deposits
    ///
    /// Example: longbridge deposits --states 0,2 --currencies HKD,USD --start 2026-01-01
    ///
    /// Example: longbridge deposits detail 2275166
    Deposits {
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20, max 20: the deposit list returns only 10 records for a
        /// larger size, so larger values are sent as 20)
        #[arg(long, aliases = ["limit", "size"], default_value = "20")]
        count: u32,
        /// Filter by state codes, comma-separated: 0 processing, 1 credited, 2 failed,
        /// 3 cancelled, 4 invalidated, 5 rejected
        #[arg(long)]
        states: Option<String>,
        /// Filter by currency codes (comma-separated, e.g. HKD,USD)
        #[arg(long)]
        currencies: Option<String>,
        /// Applied on or after this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        start: Option<String>,
        /// Applied on or before this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        end: Option<String>,
        /// Words after the command that are not a subcommand, e.g. an id without `detail`
        #[arg(hide = true)]
        stray: Vec<String>,
        #[command(subcommand)]
        cmd: Option<DepositsCmd>,
    },

    /// Renamed to `deposits detail`; kept hidden for one release so 0.35.0 calls still work
    #[command(name = "deposit-detail", hide = true)]
    DepositDetail {
        /// Deposit id, from `longbridge deposits` (items[].id)
        id: String,
    },

    /// Renamed to `withdrawals detail`; kept hidden for one release so 0.35.0 calls still work
    #[command(name = "withdrawal-detail", hide = true)]
    WithdrawalDetail {
        /// Withdrawal id, from `longbridge withdrawals` (list[].id)
        id: String,
    },

    /// Activity reward records (cash, coupon cards, prizes)
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge reward list
    /// Example: longbridge reward list --kind cash --start 2026-08-01 --end 2026-08-31
    Reward {
        #[command(subcommand)]
        cmd: RewardCmd,
    },

    /// Coupon cards and the orders they were applied to
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge coupon list
    /// Example: longbridge coupon orders --card-id bd6b40914cd411f08becae6ae6fae931
    Coupon {
        #[command(subcommand)]
        cmd: CouponCmd,
    },

    // ── Search (new) ─────────────────────────────────────────────────────────
    // ── IPO (new) ────────────────────────────────────────────────────────────
    /// IPO (new listings) commands — subscriptions, calendar, orders, profit/loss
    ///
    /// Example: longbridge ipo subscriptions
    /// Example: longbridge ipo calendar
    Ipo {
        #[command(subcommand)]
        cmd: IpoCmd,
    },

    // ── AI Agents ───────────────────────────────────────────────────────
    // Backticks render literally in `--help`, so the brand name stays bare here.
    #[allow(clippy::doc_markdown)]
    /// AI agents: discover and chat with LongbridgeAI agents
    ///
    /// Chat transport is SSE under the hood; agent runs can take 1-2 minutes.
    /// Returns (chat): `chat_uid`, `message_id`, status, answer (markdown), widgets,
    /// references, `further_questions`, `elapsed_time`.
    /// Example: longbridge agent list
    /// Example: longbridge agent workspaces
    /// Example: longbridge agent chat chatbot "分析一下 TSLA 近一个月走势"
    /// Example: longbridge agent chat chatbot `ct_uid` 12345 "继续深入"
    /// Example: longbridge agent --skill
    Agent {
        #[command(subcommand)]
        cmd: Option<AgentCmd>,
        /// Print the agent skill document for AI harnesses and exit
        // `--skills` is a silent alias kept for compatibility: the plural form
        // shipped first. Only `--skill` is advertised in `--help`.
        #[arg(long = "skill", alias = "skills")]
        skill: bool,
    },
}

#[derive(Subcommand)]
// Backticks are rendered literally in `--help`, so PineScript stays bare here.
#[allow(clippy::doc_markdown)]
pub enum QuantCmd {
    /// Run a quant indicator script against historical K-line data on the server
    ///
    /// Executes the script server-side and returns the computed indicator/plot values as JSON.
    /// Scripts are written in Navi (.nv); pass --language pine for PineScript compatibility.
    ///
    /// Periods: 1m  5m  15m  30m  1h  day  week  month  year
    ///
    /// Script source (--script takes priority over stdin):
    ///   --script TEXT   inline script text
    ///   stdin           cat script.nv | longbridge quant run TSLA.US ...
    ///
    /// The optional --input flag accepts a JSON array matching the
    /// order of input.*() calls in the script, e.g. --input '[14,2.0]'
    ///
    /// Example: longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31 --script "..."
    /// Example: cat script.nv | longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31
    /// Example: longbridge quant run 700.HK --period 1h --start 2024-01-01 --end 2024-06-30 --script "..." --input '[14]'
    /// Example: longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31 --script "..." --format json
    /// Example: longbridge quant run 700.HK --period 1m --start "2024-01-02 09:30" --end "2024-01-02 16:00" --script "..."
    /// Example: cat script.pine | longbridge quant run TSLA.US --start 2024-01-01 --end 2024-12-31 --language pine
    Run {
        /// Symbol in <CODE>.<MARKET> format, e.g. TSLA.US 700.HK
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// K-line period: 1m 5m 15m 30m 1h day week month year (default: day)
        #[arg(long, default_value = "day")]
        period: String,
        /// Start date/time for the K-line range (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: String,
        /// End date/time for the K-line range (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: String,
        /// Script text. Omit to read from stdin (e.g. echo "..." | longbridge quant run ...)
        #[arg(long)]
        script: Option<String>,
        /// Script input values as a JSON array, e.g. '[14,2.0]'
        /// Must match the order of input.*() calls in the script.
        #[arg(long)]
        input: Option<String>,
        // Backticks are rendered literally in `--help`, so PineScript stays bare here.
        #[allow(clippy::doc_markdown)]
        /// Script language: `navi` (default), or `pine` for PineScript compatibility
        #[arg(long, default_value = "navi")]
        language: String,
    },
}

#[derive(Args, Debug)]
pub struct FinanceCalendarOpts {
    /// Filter by symbol, repeatable (max 10)
    #[arg(value_parser = parse_symbol, long, value_name = "SYMBOL")]
    pub symbol: Vec<String>,
    /// Filter by symbol group: watchlist or positions (omit for all)
    #[arg(long, value_name = "FILTER")]
    pub filter: Option<String>,
    /// Filter by market: HK, US, CN, SG, JP, UK, DE, AU (omit for all)
    #[arg(long, value_name = "MARKET")]
    pub market: Option<String>,
    /// Start date (YYYY-MM-DD)
    #[arg(long)]
    pub start: Option<String>,
    /// End date (YYYY-MM-DD)
    #[arg(long)]
    pub end: Option<String>,
    /// Max events returned (default: 100)
    #[arg(long, alias = "limit", default_value = "100")]
    pub count: u32,
}

#[derive(Subcommand, Debug)]
pub enum FinanceCalendarCmd {
    /// Earnings reports (upcoming and recently announced)
    ///
    /// Example: longbridge finance-calendar report
    /// Example: longbridge finance-calendar report --symbol AAPL.US --filter watchlist --market US
    Report {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
    },
    /// Dividend announcements
    ///
    /// Example: longbridge finance-calendar dividend
    /// Example: longbridge finance-calendar dividend --filter positions
    Dividend {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
    },
    /// Stock splits and merges
    ///
    /// Example: longbridge finance-calendar split
    /// Example: longbridge finance-calendar split --market HK
    Split {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
    },
    /// IPO listings
    ///
    /// Example: longbridge finance-calendar ipo
    /// Example: longbridge finance-calendar ipo --market HK
    Ipo {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
    },
    /// Macro economic data releases
    ///
    /// Example: longbridge finance-calendar macrodata
    /// Example: longbridge finance-calendar macrodata --star 3
    Macrodata {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
        /// Importance filter, repeatable: 1, 2, or 3 stars (omit for all)
        #[arg(long, value_name = "LEVEL")]
        star: Vec<u32>,
    },
    /// Market closure days
    ///
    /// Example: longbridge finance-calendar closed
    /// Example: longbridge finance-calendar closed --market HK
    Closed {
        #[command(flatten)]
        opts: FinanceCalendarOpts,
    },
}

#[derive(Subcommand)]
pub enum InvestorsSubCmd {
    /// Show position changes between two 13F filings (NEW/ADDED/REDUCED/EXITED)
    ///
    /// By default compares the latest filing against the previous one.
    /// Use --from to compare against a specific period (e.g. 2024-12-31).
    ///
    /// Example: longbridge investors changes 1067983
    /// Example: longbridge investors changes 1067983 --from 2024-12-31
    /// Example: longbridge investors changes 1067983 --top 20
    Changes {
        /// Numeric CIK from SEC EDGAR
        cik: String,
        /// Number of changes to display (default: 50)
        #[arg(long, default_value = "50")]
        top: usize,
        /// Base period to compare against (report date, e.g. 2024-12-31).
        /// Defaults to the filing immediately before the latest one.
        #[arg(long, value_name = "PERIOD")]
        from: Option<String>,
    },
}

/// Trigger type for a grid rule.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum GridTriggerTypeArg {
    /// Trigger by absolute price spread
    Spread,
    /// Trigger by percent
    Percent,
}

impl GridTriggerTypeArg {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Spread => 1,
            Self::Percent => 2,
        }
    }
}

/// Order type used when a grid level triggers.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
#[value(rename_all = "UPPER")]
pub enum GridOrderTypeArg {
    /// Market order
    Gmo,
    /// Limit order
    Glo,
    /// Trigger-price order
    Gtg,
}

impl GridOrderTypeArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gmo => "GMO",
            Self::Glo => "GLO",
            Self::Gtg => "GTG",
        }
    }
}

/// Time in force for a grid rule.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum GridTifArg {
    /// Day
    Day,
    /// Good till cancel
    Gtc,
    /// Good till date
    Gtd,
}

impl GridTifArg {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Day => 0,
            Self::Gtc => 1,
            Self::Gtd => 6,
        }
    }
}

/// Action taken when the price crosses a grid boundary.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum GridLimitEventArg {
    /// Keep the grid running (ignore the breach)
    Ignore,
    /// Close the position at the last price
    CloseAtLast,
}

impl GridLimitEventArg {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Ignore => 1,
            Self::CloseAtLast => 2,
        }
    }
}

/// `--state` help for `stock-transfer in`, shown in `-h`.
const TRANSFER_IN_STATE_HELP: &str = "State code (default: all): 0 submitted, 1 cancelled, \
     3 completed (shares received), 5 processing, 7 partially completed, 8 failed";

/// `--state` help for `stock-transfer out`, shown in `-h`.
const TRANSFER_OUT_STATE_HELP: &str = "State code (default: all): 0 submitted (the only \
     state that can still be cancelled), 1 processing, 2 executing, 3 completed, 4 cancelled, \
     5 partially completed, 6 failed, 7 rejected";

/// Shared filter flags for `stock-transfer in` / `stock-transfer out`.
#[derive(Debug, Clone, clap::Args)]
pub struct TransferArgs {
    /// Market: HK, US, CN or SG (default: all)
    #[arg(long)]
    pub market: Option<String>,
    /// State code (default: all); each command sets its own list of codes
    #[arg(long)]
    pub state: Option<i32>,
    /// Created on or after this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
    #[arg(long)]
    pub start: Option<String>,
    /// Created on or before this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
    #[arg(long)]
    pub end: Option<String>,
    /// Page number (default: 1)
    #[arg(long, default_value = "1")]
    pub page: u32,
    /// Records per page (default: 20, max 50)
    #[arg(long, aliases = ["limit", "size"], default_value = "20")]
    pub count: u32,
}

impl TransferArgs {
    fn as_filter(&self) -> atm::TransferFilter<'_> {
        atm::TransferFilter {
            market: self.market.as_deref(),
            state: self.state,
            start: self.start.as_deref(),
            end: self.end.as_deref(),
            page: self.page,
            size: self.count,
        }
    }
}

/// `longbridge edda` subcommands.
#[derive(Subcommand)]
pub enum EddaCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List eDDA (electronic direct debit) authorizations across linked bank cards
    ///
    /// Returns authorizations[]{card_id, bank, bank_en, account (last 4 digits), card_binding
    /// (binding/bound/failed), flow (hk_edda: authorized at the bank, hk_sdda: authorized in
    /// the app), name, currency, authorization (unauthorized/authorized/authorizing/failed),
    /// failure_reason (the bank's message), max_amount (deposit limit), max_amount_unlimited,
    /// daily_max_count, daily_max_count_unlimited, expiry_date, long_term_valid, is_support
    /// (true: the bank supports this flow), doc_reviewing (documents under review),
    /// no_prior_deposit_reviewing (under review because the card has no prior deposit), status
    /// (raw code, only when authorization has no known label)}. An empty list means no card has an eDDA authorization. This is the current state;
    /// `edda status` only lists the applications filed for one card. For eDDA questions use this
    /// command alone, not bank-cards as well (same upstream call). Times are Hong Kong time
    /// (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge edda list
    List,

    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List the eDDA authorization applications filed for one bank card in one currency
    ///
    /// Most eDDA authorizations (e.g. pushed by the bank) have no application, so this is
    /// usually empty: check `longbridge edda list` first. Returns applications[]{id, flow_id, name,
    /// currency, authorization (unauthorized/authorized/authorizing/failed), status (raw code,
    /// only when authorization has no label: authorization is then absent), failure_reason,
    /// created_at, updated_at}. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge edda status --card-id 434810 --currency HKD
    Status {
        /// Bank card id: cards[].id from bank-cards (or authorizations[].card_id from edda list)
        #[arg(long)]
        card_id: String,
        /// Authorized currency, e.g. HKD or USD
        #[arg(long)]
        currency: String,
    },
}

/// `longbridge stock-transfer` subcommands.
#[derive(Subcommand)]
pub enum StockTransferCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List stock transfer-in applications (shares moving from another broker into this account)
    ///
    /// State codes (--state / state_code): 0 submitted, 1 cancelled, 3 completed (shares
    /// received), 5 processing, 7 partially completed, 8 failed. Returns records[]{id, order_id,
    /// market, broker, broker_en, code (broker code), account (the user's account at the other
    /// broker, last 4 digits), state (status text), state_code, state_label
    /// (submitted/cancelled/completed/processing/partially_completed/failed), can_modify (1: can
    /// still be cancelled or changed in the app), app_state, user_notified_broker (the user
    /// tapped "I have notified the broker" in the app; their own confirmation, not a Longbridge
    /// action), stocks[]{code, name, amount, state, state_label (processing/succeeded/failed)},
    /// created_at, updated_at, process_at, exec_at, days_in_process (days from creation until
    /// execution; for a cancelled or failed one until it ended; for an open one until today),
    /// remark, reason}, total. A failure or cancellation reason, when there is one, is in
    /// remark/reason. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge stock-transfer in
    /// Example: longbridge stock-transfer in --market HK --start 2026-01-01
    #[command(
        mut_arg("state", |arg| arg.help(TRANSFER_IN_STATE_HELP))
    )]
    In {
        #[command(flatten)]
        filter: TransferArgs,
    },

    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List stock transfer-out applications (shares moving from this account to another broker)
    ///
    /// State codes (--state / state_code): 0 submitted (the only state that can still be
    /// cancelled), 1 processing, 2 executing, 3 completed, 4 cancelled, 5 partially completed,
    /// 6 failed, 7 rejected. Returns records[]{id, broker, broker_en, code (broker code),
    /// account (last 4 digits), state, state_code, state_label (submitted/processing/executing/
    /// completed/cancelled/partially_completed/failed/rejected), app_state,
    /// user_notified_broker, stocks[]{code, name, amount, state, state_label}, created_at,
    /// updated_at, agree_at, refuse_at, cancel_at, process_at, exec_at, days_in_process,
    /// reason}. A rejection or cancellation reason, when there is one, is in reason. Times are
    /// Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge stock-transfer out --state 0
    #[command(
        mut_arg("state", |arg| arg.help(TRANSFER_OUT_STATE_HELP))
    )]
    Out {
        #[command(flatten)]
        filter: TransferArgs,
    },
}

/// `longbridge reward` subcommands.
#[derive(Subcommand)]
pub enum RewardCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List activity reward records (cash, coupon cards, prizes), newest first
    ///
    /// With --start/--end (on send_time) the command pages through up to 300 records and
    /// returns searched_all instead of total (false: older records were not read, so a missing
    /// reward may be among them); records not issued yet (no send_time) are always included.
    /// Returns {rewards[]{reward_type (the server's code, only when it sent one),
    /// reward_type_label (cash/gift/coupon/task), record_id,
    /// activity_title, title, description, card_type, card_status, prize_type,
    /// prize_type_label (physical: shipped goods), amount, currency, status, status_label
    /// (upcoming/cancelled/exited_activity/unclaimed/issuing/issued/failed/exchanged/expired/
    /// refunded), deliver_status, deliver_status_label (issued prizes only), send_time,
    /// start_time, end_time, effective_time, receive_deadline}, total (all records of this
    /// type; only without --start/--end)}. A reward is identified by activity_title and
    /// send_time; coupon cards it granted are listed by `coupon list`. Times are Hong Kong time
    /// (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge reward list
    /// Example: longbridge reward list --kind cash --start 2026-08-01 --end 2026-08-31
    List {
        /// Reward type: cash, gift, coupon or task (default: all)
        #[arg(long)]
        kind: Option<String>,
        /// Issued on or after this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        start: Option<String>,
        /// Issued on or before this date (yyyy-mm-dd as a Hong Kong date, or RFC3339)
        #[arg(long)]
        end: Option<String>,
        /// Page number (default: 1; ignored with --start/--end)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20, max 50; ignored with --start/--end)
        #[arg(long, aliases = ["limit", "size"], default_value = "20")]
        count: u32,
    },
}

/// `longbridge coupon` subcommands.
#[derive(Subcommand)]
pub enum CouponCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List coupon cards (commission-free, platform-fee deduction, stock, quote, cash, IPO, …)
    ///
    /// description is shortened and detail omitted unless --with-terms is set. Returns
    /// {cards[]{card_id, card_type, title, title_sec, description, detail, card_status,
    /// card_status_label (unused/used/expired/redeeming/in_use/processing), start_time, end_time
    /// (absent with no_expiry: true for a card that never expires), activate_time, amount,
    /// currency, available_trade_session, trade_sessions, subscription_id, and the terms of the
    /// card's own type (the other types are absent): commission{markets, targets
    /// (stocks/options/warrants/ETF/LOF), rebate_rate, bz_types (0 stocks, 1 options, 2 warrants, 3
    /// ETF, 4 LOF), commission_balance, commission_duration (seconds; 200 years or more is
    /// lifetime), unlimited (kind of commission card: 0 time-limited free commission, 1 rebate, 2
    /// deduction, 6 per-use card with a fixed amount per use (amount / usage_count), 7 per-use
    /// discount card capped at amount_limit per use), commission_expired_time, usage_count,
    /// lave_usage_count, settlement_model, amount_limit, superposition}, cash{receive_duration
    /// (meaning not confirmed)}, coffee_coupon{coupon_channel, coupon_id, coupon_no,
    /// is_available_all_store, period_type, settled_store_id, store_id_list, store_list[]{store_id,
    /// store_name}, threshold, use_limit}, ai_benefit{benefit_days (days), benefit_start,
    /// benefit_end, benefit_tag}, quote{…} and fundamental{…} (each {current_end_time,
    /// inapplicable, investor_type (0 any, 1 non-professional, 2 professional), manual_activate,
    /// markets, member_investor_type, pair_spu_no, quote_duration (seconds; 200 years or more is
    /// lifetime), quote_market, quote_tags, superposition}), stock{counter_id, counter_name,
    /// amount, redemption_type, send_way, optional_counters[]{counter_id, shares},
    /// fallback{enabled, type, counter_id, shares}}, stock_fragment{counter_id, counter_name,
    /// market, markets, underlying_type (as bz_types), amounts}, ipo{subscription_id},
    /// ipo_commission{bz_types (1 financing IPO, 2 cash IPO), counter_id, counter_name,
    /// financing_limit}, ipo_interest{discount_rate (annual rate)}, platform_fee_deduct{bz_types,
    /// counter_id, counter_name, markets, usage_count, lave_usage_count, superposition},
    /// finance_interest{discount_mode, discount_rate, superposition} (the meaning of all three
    /// is not confirmed),
    /// fund_deduct{max_risk_level, min_order_amount, order_types, underlying_type,
    /// underlying_values, underlying_names}, crypto{fallback{enabled, counter_id},
    /// optional_counters[]{counter_id}}}, total, expired_count}. Which orders a card was applied
    /// to: `coupon orders`. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge coupon list
    /// Example: longbridge coupon list --status expired --card-type commission
    List {
        /// valid (default: not expired — unused, in use or used) or expired
        #[arg(long)]
        status: Option<String>,
        /// Card type, e.g. commission, platform_fee_deduct, stock, quote, cash (default: all)
        #[arg(long)]
        card_type: Option<String>,
        /// Include each card's full terms of use (description, detail)
        #[arg(long)]
        with_terms: bool,
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20, max 50)
        #[arg(long, aliases = ["limit", "size"], default_value = "20")]
        count: u32,
    },

    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// List the orders a coupon card was applied to
    ///
    /// Returns {card_id, locked[] (orders holding the card, rebate not settled yet), settled[]
    /// (rebate settled)}, each {order_id, state, state_val, executed_price, executed_quantity,
    /// currency, rebate, rebate_dt (rebate date as the server sends it), settlement_currency}.
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge coupon orders --card-id bd6b40914cd411f08becae6ae6fae931
    Orders {
        /// Coupon card id: cards[].card_id from `coupon list` (32 hex characters)
        #[arg(long)]
        card_id: String,
    },
}

/// Shared grid rule flags for `submit` / `replace`. `trigger-up/down` are
/// interpreted as percent or spread according to `--trigger-type`.
#[derive(Debug, Clone, clap::Args)]
pub struct GridRuleArgs {
    /// Base price the grid is anchored to (must be within [lower-price, upper-price])
    #[arg(long)]
    pub base_price: String,
    /// Upper price bound
    #[arg(long)]
    pub upper_price: String,
    /// Lower price bound
    #[arg(long)]
    pub lower_price: String,
    /// Trigger type: percent | spread
    #[arg(long)]
    pub trigger_type: GridTriggerTypeArg,
    /// Upward trigger value (percent or spread, per --trigger-type)
    #[arg(long)]
    pub trigger_up: String,
    /// Downward trigger value (percent or spread, per --trigger-type)
    #[arg(long)]
    pub trigger_down: String,
    /// Quantity per trigger
    #[arg(long)]
    pub quantity: String,
    /// Quantity handled at the upper bound (must be greater than --lower-quantity)
    #[arg(long)]
    pub upper_quantity: String,
    /// Quantity handled at the lower bound
    #[arg(long)]
    pub lower_quantity: String,
    /// Order type for both sides: GMO | GLO | GTG
    #[arg(long, default_value = "GMO", ignore_case = true)]
    pub order_type: GridOrderTypeArg,
    /// Override sell-side (upper) order type
    #[arg(long)]
    pub order_type_up: Option<GridOrderTypeArg>,
    /// Override buy-side (lower) order type
    #[arg(long)]
    pub order_type_down: Option<GridOrderTypeArg>,
    /// Time in force: day | gtc | gtd
    #[arg(long, default_value = "gtc")]
    pub tif: GridTifArg,
    /// Expiry for GTD: RFC3339 (e.g. 2026-11-10T08:00:00Z) or unix seconds
    #[arg(long)]
    pub expire: Option<String>,
    /// Regular trading hours (`OutsideRTH` convention): 0=default, 1=RTH only,
    /// 2=include pre/post-market. The symbol must allow it — see `grid info`
    /// → `channel_info.support_rth`.
    #[arg(long, default_value = "0")]
    pub rth: i32,
    /// Allow a single grid level to trigger multiple times
    #[arg(long)]
    pub multiple_trigger: bool,
    /// Allow short selling
    #[arg(long)]
    pub support_shortsell: bool,
    /// Action at the upper bound: ignore | close-at-last
    #[arg(long, default_value = "ignore")]
    pub upper_event: GridLimitEventArg,
    /// Action at the lower bound: ignore | close-at-last
    #[arg(long, default_value = "ignore")]
    pub lower_event: GridLimitEventArg,
    /// Sell-side order-book depth (-5..5, 0 = use order type)
    #[arg(long, default_value = "0")]
    pub sell_depth: i32,
    /// Buy-side order-book depth (-5..5, 0 = use order type)
    #[arg(long, default_value = "0")]
    pub buy_depth: i32,
}

/// Grid trading subcommands.
#[derive(Subcommand)]
pub enum GridCmd {
    /// Preview a new grid order (dry run); add --execute <CODE> to submit it
    Submit {
        /// Symbol (e.g. 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Settlement currency — match the symbol's market (HK→HKD, US→USD);
        /// see `grid info` → `channel_info.settlement_currency`
        #[arg(long, default_value = "HKD")]
        currency: String,
        #[command(flatten)]
        rule: GridRuleArgs,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be submited, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
        /// Agree to the strategy risk disclosure without an interactive prompt
        #[arg(long)]
        agree_terms: bool,
    },
    /// Preview replacing a grid order's rule (dry run); add --execute <CODE> to apply it
    Replace {
        /// Grid order ID
        order_id: String,
        #[command(flatten)]
        rule: GridRuleArgs,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be replaceed, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },
    /// Show grid order detail
    Detail {
        /// Grid order ID
        order_id: String,
    },
    /// Show grid trigger history
    Triggers {
        /// Grid order ID
        order_id: String,
        /// Page number
        #[arg(long)]
        page: Option<i32>,
        /// Records per page
        #[arg(long)]
        limit: Option<i32>,
    },
    /// Preview cancelling a grid order (dry run); add --execute <CODE> to cancel it
    Cancel {
        /// Grid order ID
        order_id: String,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be canceled, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },
    /// Preview suspending a grid order (dry run); add --execute <CODE> to suspend it
    Suspend {
        /// Grid order ID
        order_id: String,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be suspended, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },
    /// Preview restarting a suspended grid order (dry run); add --execute <CODE> to restart it
    Restart {
        /// Grid order ID
        order_id: String,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be restarted, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },
    /// Show a symbol's grid-trading info: lot size, last price, strategy authorization, currency
    Info {
        /// Symbol (e.g. 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },
    /// Submit the strategy risk-disclosure questionnaire (compliance authorization)
    Questionnaire,
}

#[derive(Subcommand)]
pub enum DcaCmd {
    /// Create a new recurring investment plan
    ///
    /// Frequency: daily | weekly | fortnightly (every two weeks) | monthly
    /// Day of week (weekly/fortnightly): mon tue wed thu fri
    /// Day of month (monthly): 1–28
    /// Example: longbridge dca create AAPL.US --amount 500 --frequency monthly --day-of-month 15
    /// Example: longbridge dca create 700.HK --amount 1000 --frequency weekly --day-of-week mon
    Create {
        /// Symbol in <CODE>.<MARKET> format (e.g. AAPL.US 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Amount per investment period (as a decimal string, e.g. 500)
        #[arg(long)]
        amount: String,
        /// Investment frequency: daily | weekly | fortnightly (every two weeks) | monthly
        #[arg(long)]
        frequency: DcaFrequency,
        /// Day of week for weekly/fortnightly: mon tue wed thu fri
        #[arg(long)]
        day_of_week: Option<DcaDayOfWeek>,
        /// Day of month for monthly plans (1–28)
        #[arg(long)]
        day_of_month: Option<String>,
        /// Allow margin financing for the investment amount (default: false)
        #[arg(long)]
        allow_margin: bool,
        /// Agree to the Terms and Conditions without interactive prompt
        #[arg(long)]
        agree_terms: bool,
    },

    /// Update an existing recurring investment plan
    ///
    /// Only the fields provided will be updated.
    /// Example: longbridge dca update `<PLAN_ID>` --amount 800
    /// Example: longbridge dca update `<PLAN_ID>` --frequency weekly --day-of-week fri
    Update {
        /// Plan ID (from `longbridge dca`)
        plan_id: String,
        /// New amount per investment period
        #[arg(long)]
        amount: Option<String>,
        /// New investment frequency: daily | weekly | fortnightly (every two weeks) | monthly
        #[arg(long)]
        frequency: Option<DcaFrequency>,
        /// Day of week for weekly/fortnightly: mon tue wed thu fri
        #[arg(long)]
        day_of_week: Option<DcaDayOfWeek>,
        /// Day of month for monthly plans (1–28)
        #[arg(long)]
        day_of_month: Option<String>,
        /// Allow margin financing
        #[arg(long)]
        allow_margin: Option<bool>,
    },

    /// Pause a recurring investment plan
    ///
    /// Example: longbridge dca pause `<PLAN_ID>`
    Pause {
        /// Plan ID to suspend
        plan_id: String,
    },

    /// Resume a paused recurring investment plan
    ///
    /// Example: longbridge dca resume `<PLAN_ID>`
    Resume {
        /// Plan ID to resume
        plan_id: String,
    },

    /// Permanently stop a recurring investment plan
    ///
    /// Example: longbridge dca stop `<PLAN_ID>`
    Stop {
        /// Plan ID to terminate
        plan_id: String,
    },

    /// Show trade history for a recurring investment plan
    ///
    /// Example: longbridge dca history `<PLAN_ID>`
    /// Example: longbridge dca history `<PLAN_ID>` --page 2 --limit 50
    History {
        /// Plan ID (from `longbridge dca`)
        plan_id: String,
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Records per page (default: 20)
        #[arg(long, default_value = "20")]
        limit: u32,
    },

    /// Show recurring investment statistics summary
    ///
    /// Returns total invested amount, total profit, plan counts, and nearest upcoming plans.
    /// Example: longbridge dca stats
    /// Example: longbridge dca stats --symbol AAPL.US
    Stats {
        /// Filter statistics by symbol
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
    },

    /// Calculate the next trade date for given plan parameters
    ///
    /// Example: longbridge dca calc-date AAPL.US --frequency monthly --day-of-month 15
    /// Example: longbridge dca calc-date 700.HK --frequency weekly --day-of-week mon
    #[command(name = "calc-date")]
    CalcDate {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Investment frequency: daily | weekly | fortnightly | monthly
        #[arg(long)]
        frequency: DcaFrequency,
        /// Day of week for weekly/fortnightly: mon tue wed thu fri
        #[arg(long)]
        day_of_week: Option<DcaDayOfWeek>,
        /// Day of month for monthly plans (1–28)
        #[arg(long)]
        day_of_month: Option<String>,
    },

    /// Check whether symbols support recurring investment
    ///
    /// Example: longbridge dca check AAPL.US 700.HK TSLA.US
    Check {
        /// One or more symbols in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Set the pre-trade reminder hours
    ///
    /// Valid values: 1 | 6 | 12
    /// Example: longbridge dca set-reminder 6
    #[command(name = "set-reminder")]
    SetReminder {
        /// Hours before trade to send reminder: 1 | 6 | 12
        hours: DcaReminderHours,
    },
}

#[derive(ValueEnum, Clone, Debug)]
pub enum IndustryRankMarket {
    #[value(name = "US")]
    Us,
    #[value(name = "HK")]
    Hk,
    #[value(name = "SG")]
    Sg,
    #[value(name = "CN")]
    Cn,
}

impl IndustryRankMarket {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Hk => "HK",
            Self::Sg => "SG",
            Self::Cn => "CN",
        }
    }
}

#[derive(ValueEnum, Clone, Debug)]
pub enum IndustryRankIndicator {
    #[value(name = "leading-gainer")]
    LeadingGainer,
    #[value(name = "today-trend")]
    TodayTrend,
    #[value(name = "popularity")]
    Popularity,
    #[value(name = "market-cap")]
    MarketCap,
    #[value(name = "revenue")]
    Revenue,
    #[value(name = "revenue-growth")]
    RevenueGrowth,
    #[value(name = "net-profit")]
    NetProfit,
    #[value(name = "net-profit-growth")]
    NetProfitGrowth,
}

impl IndustryRankIndicator {
    pub fn as_api_value(&self) -> &'static str {
        match self {
            Self::LeadingGainer => "0",
            Self::TodayTrend => "1",
            Self::Popularity => "2",
            Self::MarketCap => "3",
            Self::Revenue => "4",
            Self::RevenueGrowth => "5",
            Self::NetProfit => "6",
            Self::NetProfitGrowth => "7",
        }
    }
}

#[derive(ValueEnum, Clone, Debug)]
pub enum IndustryRankSortType {
    /// Flat single-level list (default)
    #[value(name = "single")]
    Single,
    /// Hierarchical multi-level tree
    #[value(name = "multi")]
    Multi,
}

impl IndustryRankSortType {
    pub fn as_api_value(&self) -> &'static str {
        match self {
            Self::Single => "0",
            Self::Multi => "1",
        }
    }
}

#[derive(Subcommand)]
pub enum ScreenerCmd {
    /// List stock-selection strategies and their filter conditions
    ///
    /// Default: platform preset strategies (use ID with `screener run`).
    /// --mine:  your saved strategies.
    ///
    /// The `id` field in the output is passed to `screener run <ID>`.
    ///
    /// Example: longbridge screener strategies
    /// Example: longbridge screener strategies --market HK
    /// Example: longbridge screener strategies --mine
    Strategies {
        /// Show user's saved strategies
        #[arg(long)]
        mine: bool,
        /// Market: US | HK | CN | SG (default: US)
        #[arg(long, default_value = "US")]
        market: String,
    },

    /// Run a saved strategy by its ID (from `screener strategies` output)
    ///
    /// The strategy's built-in market and filter conditions are applied automatically.
    /// Output columns: prevclose, prevchg, marketcap, salesgrowthyoy, pettm, pbmrq, industry.
    /// Use --show to add extra columns; run `screener indicators` to discover valid keys.
    ///
    /// Example: longbridge screener run 42
    /// Example: longbridge screener run 42 --sort pettm --order desc
    /// Example: longbridge screener run 42 --page 1 --count 50
    /// Example: longbridge screener run 42 --show roe --show divyld
    Run {
        /// Strategy ID from `screener strategies` output
        id: i64,
        /// Sort by indicator key (default: prevchg desc). Default column indices: 0=prevclose 1=prevchg 2=marketcap 3=salesgrowthyoy 4=pettm 5=pbmrq 6=industry
        #[arg(long)]
        sort: Option<String>,
        /// Sort direction: desc (default) | asc
        #[arg(long, default_value = "desc")]
        order: String,
        /// Extra columns to display without adding a filter condition
        #[arg(long = "show", value_name = "KEY")]
        show: Vec<String>,
        /// Page number (default: 0)
        #[arg(long, default_value = "0")]
        page: u32,
        /// Records per page (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Filter stocks with custom indicator conditions
    ///
    /// Condition format: KEY:MIN:MAX or KEY:MIN:MAX:k=v,k=v for technical indicators.
    /// Omit either bound to leave it open: `pettm:10:` means P/E >= 10, `pettm::50` means P/E <= 50.
    /// Technical indicators use `tech_values` instead of min/max; run `screener indicators --format json`
    /// to see valid `tech_values` options per key (field: `tech_values`).
    /// Output columns: prevclose, prevchg, marketcap, salesgrowthyoy, pettm, pbmrq, industry.
    /// Use --show to add extra columns.
    ///
    /// Example: longbridge screener filter pettm:10:50 roe:5: --market HK
    /// Example: longbridge screener filter marketcap:100: divyld:3: --market US
    /// Example: longbridge screener filter `macd_day:::category=goldenfork,period=day` --market HK
    /// Example: longbridge screener filter `pettm::20` --market HK --page 1 --count 50
    Filter {
        /// Filter conditions in KEY:MIN:MAX format
        #[arg(value_name = "KEY:MIN:MAX")]
        conditions: Vec<String>,
        /// Market: US | HK | CN (default: US)
        #[arg(long, default_value = "US")]
        market: String,
        /// Sort by indicator key (default: prevchg desc). Default column indices: 0=prevclose 1=prevchg 2=marketcap 3=salesgrowthyoy 4=pettm 5=pbmrq 6=industry
        #[arg(long)]
        sort: Option<String>,
        /// Sort direction: desc (default) | asc
        #[arg(long, default_value = "desc")]
        order: String,
        /// Extra columns to display without adding a filter condition
        #[arg(long = "show", value_name = "KEY")]
        show: Vec<String>,
        /// Page number (default: 0)
        #[arg(long, default_value = "0")]
        page: u32,
        /// Records per page (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// List all available filter indicators with keys and value ranges
    ///
    /// Use keys to build conditions for `screener filter` (without the `filter_` prefix).
    ///
    /// Example: longbridge screener indicators
    /// Example: longbridge screener indicators --symbol AAPL.US
    Indicators {
        /// Filter to indicators relevant for this symbol
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
    },
}

#[derive(ValueEnum, Clone, Debug)]
pub enum StockEventSort {
    #[value(name = "hot")]
    Hot,
    #[value(name = "time")]
    Time,
    #[value(name = "change")]
    Change,
}

impl StockEventSort {
    pub fn as_api_value(&self) -> u8 {
        match self {
            Self::Time => 0,
            Self::Change => 1,
            Self::Hot => 2,
        }
    }
}

#[derive(Subcommand)]
pub enum BrokerHoldingCmd {
    /// Full broker holding detail list
    ///
    /// Example: longbridge broker-holding detail 700.HK
    Detail {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },
    /// Daily holding history for a specific broker
    ///
    /// The --broker value is the `parti_no` shown in the top/detail tables.
    /// Example: longbridge broker-holding daily 700.HK --broker B01224
    Daily {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Broker participant number from the `parti_no` column (e.g. B01224)
        #[arg(long, value_name = "PARTI_NO")]
        broker: String,
    },
}

#[derive(Subcommand)]
pub enum AhPremiumCmd {
    /// AH premium intraday timeshare data
    ///
    /// Example: longbridge ah-premium intraday 939.HK
    Intraday {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },
}

#[derive(Subcommand)]
pub enum ProfitAnalysisCmd {
    /// Individual stock P&L detail with transaction flows
    ///
    /// Example: longbridge profit-analysis detail 700.HK
    /// Example: longbridge profit-analysis detail 700.HK --start 2025-01-01 --end 2025-12-31
    /// Example: longbridge profit-analysis detail 700.HK --derivative
    Detail {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: Option<String>,
        /// End date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: Option<String>,
        /// Currency filter (e.g. HKD, USD, CNH)
        #[arg(long)]
        currency: Option<String>,
        /// Show derivative flows instead of underlying
        #[arg(long)]
        derivative: bool,
        /// Flows page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Flows page size (default: 30)
        #[arg(long, default_value = "30")]
        size: u32,
    },

    /// US accounts only: realized (closed-position) P&L by asset category.
    ///
    /// Example: longbridge profit-analysis realized
    /// Example: longbridge profit-analysis realized --category stock
    /// Example: longbridge profit-analysis realized --currency USD --format json
    Realized {
        /// Asset category filter: all (default) | stock | option | crypto
        #[arg(long, default_value = "all")]
        category: String,
        /// Currency (default: USD)
        #[arg(long, default_value = "USD")]
        currency: String,
    },

    /// Stock P&L by market with pagination
    ///
    /// Example: longbridge profit-analysis by-market
    /// Example: longbridge profit-analysis by-market HK
    /// Example: longbridge profit-analysis by-market US --page 1 --size 50
    ByMarket {
        /// Market filter (e.g. HK, US, SH, SZ)
        market: Option<String>,
        /// Start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: Option<String>,
        /// End date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: Option<String>,
        /// Currency filter (e.g. HKD, USD, CNH)
        #[arg(long)]
        currency: Option<String>,
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: u32,
        /// Page size (default: 50)
        #[arg(long, default_value = "50")]
        size: u32,
    },
}

#[derive(Subcommand)]
pub enum AlertCmd {
    /// Add a price alert
    ///
    /// Example: longbridge alert add TSLA.US --price 200 --direction rise
    Add {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Target price or percentage value
        #[arg(long)]
        price: String,
        /// Direction: rise | fall
        #[arg(long, default_value = "rise")]
        direction: String,
        /// Alert type: price | percent
        #[arg(long, default_value = "price")]
        alert_type: String,
        /// Frequency: once | daily | every
        #[arg(long, default_value = "once")]
        frequency: String,
        /// Optional note
        #[arg(long)]
        note: Option<String>,
    },
    /// Delete a price alert by id (from `longbridge alert` list)
    ///
    /// Example: longbridge alert delete 486469
    Delete {
        /// Alert id from the `id` column in `longbridge alert`
        id: String,
    },
    /// Enable a price alert by id
    ///
    /// Example: longbridge alert enable 486469
    Enable {
        /// Alert id from the `id` column in `longbridge alert`
        id: String,
    },
    /// Disable a price alert by id
    ///
    /// Example: longbridge alert disable 486469
    Disable {
        /// Alert id from the `id` column in `longbridge alert`
        id: String,
    },
}

#[derive(Subcommand)]
pub enum DepositsCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// Show one deposit record's details: why it was rejected or is held, the receiving bank and the fee
    ///
    /// Returns {id, created_at, credited_at, currency, amount, receivable_amount, fee, state,
    /// state_code, state_label, remark (the reviewer's note; only when the customer may see it
    /// and the deposit was not credited, as in the app; when absent, do not guess a reason),
    /// bank_operation_type_name, receiving_bank_name, receiving_bank_account (last 4 digits),
    /// paying_bank_name, paying_bank_account (last 4 digits), voucher_count, modify_fields
    /// (fields the customer is asked to correct), ...}; see --schema for every field. Times are
    /// Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge deposits detail 2275166
    Detail {
        /// Deposit id, from `longbridge deposits` (items[].id)
        id: String,
    },
}

#[derive(Subcommand)]
pub enum WithdrawalsCmd {
    // Backticks render literally in `--help`, so field names stay bare here.
    #[allow(clippy::doc_markdown)]
    /// Show one withdrawal record's details: Longbridge's note, the progress and the expected arrival
    ///
    /// Returns {id, created_at, currency, amount, fee, mmf_fee, state, state_label,
    /// state_description, admin_remark, statement_remark (both shown to the customer in the
    /// app), bank_name, bank_account (last 4 digits), swift_code, progress[]{title, desc, reached,
    /// time, estimate_time, estimate_desc, sub_steps}, ...}; see --schema for every field.
    /// reached=true means the withdrawal got to that step, not that the step finished; a step
    /// not reached has only an estimate. Times are Hong Kong time (+08:00).
    ///
    /// Not available for accounts in the US data center (there is no US equivalent).
    ///
    /// Example: longbridge withdrawals detail 88
    Detail {
        /// Withdrawal id, from `longbridge withdrawals` (list[].id)
        id: String,
    },
}

/// New form of a command renamed after 0.35.0, keyed by its clap path.
pub(crate) fn renamed_command(command: &str) -> Option<&'static str> {
    match command {
        "deposit-detail" => Some("longbridge deposits detail <ID>"),
        "withdrawal-detail" => Some("longbridge withdrawals detail <ID>"),
        _ => None,
    }
}

/// Tell a table-mode caller that `command` was renamed. JSON mode stays
/// silent on success so stderr is empty or a single JSON object; a failure
/// carries the same note in the error's `hints`.
pub(crate) fn warn_renamed(command: &str, format: &OutputFormat) {
    if let (OutputFormat::Pretty, Some(new)) = (format, renamed_command(command)) {
        eprintln!(
            "warning: `longbridge {command}` is renamed to `{new}`; \
             the old name will be removed in a later release"
        );
    }
}

/// The usage error for words after `deposits` / `withdrawals` that are not a
/// subcommand (`deposits 123`, `deposits detial 5`): name the `detail` form,
/// with the id when one was given. `None` when there are no such words.
pub(crate) fn stray_words_error(list: &str, stray: &[String]) -> Option<anyhow::Error> {
    let word = stray.first()?;
    let is_id = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    let id = if is_id(word) {
        word.as_str()
    } else {
        stray
            .get(1)
            .map_or("<ID>", |w| if is_id(w) { w.as_str() } else { "<ID>" })
    };
    let typo = !is_id(word) && edit_distance(&word.to_ascii_lowercase(), "detail") <= 2;
    let lead = if typo {
        format!("unknown `{list}` subcommand '{word}'; did you mean `detail`?")
    } else {
        format!("unknown `{list}` subcommand '{word}'.")
    };
    Some(anyhow::anyhow!(
        "{lead} To show one record run `longbridge {list} detail {id}`; to list records \
         run `longbridge {list}` with no subcommand"
    ))
}

/// Levenshtein distance, for the `detail` typo hint above.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

#[derive(Subcommand)]
pub enum DividendCmd {
    /// Dividend distribution scheme details
    ///
    /// Example: longbridge dividend detail AAPL.US
    Detail {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },
}

#[derive(Subcommand)]
pub enum InstitutionRatingCmd {
    /// Historical institution rating and target price detail
    ///
    /// Example: longbridge institution-rating detail TSLA.US
    Detail {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
    },
}

#[derive(Subcommand)]
pub enum FinancialReportCmd {
    /// AI earnings summary + peer company earnings dates
    ///
    /// Returns an AI-generated earnings summary, beat/miss on revenue / EBIT /
    /// net asset value per share vs consensus, and a list of peer companies
    /// with their upcoming earnings dates.
    ///
    /// Example: longbridge financial-report snapshot AAPL.US
    /// Example: longbridge financial-report snapshot AAPL.US --report qf --year 2024 --period 4
    Snapshot {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Report type: qf (quarterly) | saf (semi-annual) | af (annual)
        #[arg(long)]
        report: Option<String>,
        /// Fiscal year (e.g. 2024)
        #[arg(long)]
        year: Option<u32>,
        /// Fiscal period (e.g. 1 2 3 4)
        #[arg(long)]
        period: Option<String>,
    },

    /// US accounts only: key financial ratios (ROE, gross margin, net margin, debt-to-assets).
    ///
    /// Example: longbridge financial-report key-metrics AAPL.US
    /// Example: longbridge financial-report key-metrics AAPL.US --report annual
    KeyMetrics {
        /// Symbol in <CODE>.<MARKET> format (US market only)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Report period: annual (default) | quarterly
        #[arg(long)]
        report: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum PortfolioCmd {
    /// Short-selling margin deposit details for the current account
    ///
    /// Example: longbridge portfolio short-margin
    #[command(name = "short-margin")]
    ShortMargin,
}

#[derive(Subcommand)]
pub enum IpoCmd {
    /// List IPO stocks currently in filing or subscription stage
    Subscriptions,
    /// List IPO stocks in wait-listing (grey market) stage
    WaitListing,
    /// List recently listed IPO stocks
    Listed {
        #[arg(long, default_value = "1")]
        page: u32,
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },
    /// Show the IPO calendar (all upcoming and recent IPOs)
    Calendar,
    /// Show IPO detail: profile and timeline for a symbol
    ///
    /// Example: longbridge ipo detail 6810.HK
    /// Example: longbridge ipo detail SUJA.US
    Detail {
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Market: HK (default) or US
        #[arg(long, default_value = "HK")]
        market: String,
    },
    /// IPO orders (active + history) for the current account
    ///
    /// Without a subcommand, lists active and historical orders.
    /// Example: longbridge ipo orders
    /// Example: longbridge ipo orders --status 4
    /// Example: longbridge ipo orders detail 2452504
    Orders {
        #[arg(long)]
        market: Option<String>,
        /// Status filter for history: 0=all, 1=subscribed, 2=debit-failed, 3=not-won, 4=won, 5=cancelled
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value = "1")]
        page: u32,
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
        #[command(subcommand)]
        cmd: Option<IpoOrderCmd>,
    },
    /// Show IPO profit/loss summary and items for a period
    #[command(name = "profit-loss")]
    ProfitLoss {
        /// Period: 1m | 3m | 6m | 1y | all
        #[arg(long, default_value = "all")]
        period: String,
        #[arg(long, default_value = "1")]
        page: u32,
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },
    /// List US IPO stocks currently in subscription stage
    #[command(name = "us-subscriptions")]
    UsSubscriptions,
    /// List US IPO stocks in wait-listing stage
    #[command(name = "us-wait-listing")]
    UsWaitListing,
    /// List recently listed US IPO stocks
    #[command(name = "us-listed")]
    UsListed {
        #[arg(long, default_value = "1")]
        page: u32,
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },
}

#[derive(Subcommand)]
pub enum IpoOrderCmd {
    /// Full detail for a single IPO order
    ///
    /// Example: longbridge ipo orders detail 2452504
    Detail {
        /// IPO order ID
        order_id: String,
    },
}

#[derive(Subcommand)]
pub enum WatchlistCmd {
    /// Show securities in a specific watchlist group (by ID or name)
    ///
    /// Example: longbridge watchlist show 123
    /// Example: longbridge watchlist show "Tech Stocks"
    Show {
        /// Group ID (numeric) or group name (string)
        group: String,
    },

    /// Create a new watchlist group
    ///
    /// Returns the new group ID.
    /// Example: longbridge watchlist create "Tech Stocks"
    Create {
        /// Display name for the new group
        name: String,
    },

    /// Delete a watchlist group (prompts for confirmation)
    ///
    /// Example: longbridge watchlist delete 123
    /// Example: longbridge watchlist delete 123 --purge
    Delete {
        /// Group ID (from `longbridge watchlist`)
        id: i64,
        /// Also remove all securities inside the group
        #[arg(long)]
        purge: bool,
        /// Skip confirmation prompt (useful for scripting and AI agents)
        #[arg(long, short = 'y')]
        yes: bool,
    },

    /// Add/remove securities in a group, or rename it
    ///
    /// Example: longbridge watchlist update 123 --add TSLA.US --add AAPL.US
    /// Example: longbridge watchlist update 123 --remove 700.HK
    /// Example: longbridge watchlist update 123 --name "New Name"
    Update {
        /// Group ID (from `longbridge watchlist`)
        id: i64,
        /// New display name (optional)
        #[arg(long)]
        name: Option<String>,
        /// Symbols to add (repeatable: --add TSLA.US --add AAPL.US)
        #[arg(long)]
        add: Vec<String>,
        /// Symbols to remove (repeatable: --remove 700.HK)
        #[arg(long)]
        remove: Vec<String>,
        /// Update mode: add (default) | remove | replace (overwrite with --add list)
        #[arg(long, default_value = "add")]
        mode: String,
    },

    /// Pin or unpin securities so they appear at the top of a watchlist group
    ///
    /// Example: longbridge watchlist pin TSLA.US AAPL.US
    /// Example: longbridge watchlist pin --remove 700.HK
    Pin {
        /// Symbols to pin (positional; omit to use --remove)
        securities: Vec<String>,
        /// Symbols to unpin (repeatable: --remove 700.HK)
        #[arg(long)]
        remove: Vec<String>,
    },
}

#[derive(Subcommand)]
// Backticks render literally in `--help`, so the mode names stay bare here.
#[allow(clippy::doc_markdown)]
pub enum AgentCmd {
    /// List chat-capable AI agents (all workspaces by default)
    ///
    /// Traverses every workspace sequentially when --workspace is omitted.
    /// Only published agents can chat. Lists conversational modes (chat,
    /// agentic_chat); others such as workflow are hidden with a note on
    /// stderr saying what was withheld. Pass --all to list every mode.
    /// Public agents usable by any account (e.g. chatbot) are fetched from
    /// the platform catalog and shown under workspace "Public: Longbridge";
    /// --public lists only that catalog.
    /// Example: longbridge agent list
    /// Example: longbridge agent list --workspace 33 --name 选股
    /// Example: longbridge agent list --public
    /// Example: longbridge agent list --all
    List {
        /// Workspace ID; omit to traverse all workspaces
        #[arg(long)]
        workspace: Option<String>,
        /// Show only the platform's public agents (skips your workspaces)
        // Also conflicts with the paging flags: the catalog is fetched whole,
        // so honouring `--page`/`--count` here would be a lie. `requires` on
        // those two is not enough — clap skips it once `--workspace`, the arg
        // they require, is itself excluded by `--public`.
        #[arg(long, conflicts_with_all = ["workspace", "page", "count"])]
        public: bool,
        /// Fuzzy name filter (server-side)
        #[arg(long)]
        name: Option<String>,
        /// Show only published (chat-able) agents
        #[arg(long)]
        published: bool,
        /// Include agents of every mode, not just chat (e.g. workflow agents)
        #[arg(long)]
        all: bool,
        /// Page number (only with --workspace)
        #[arg(long, default_value = "1", requires = "workspace")]
        page: u32,
        /// Page size (only with --workspace)
        #[arg(long, alias = "limit", default_value = "20", requires = "workspace")]
        count: u32,
    },

    /// Chat with an agent (first round or follow-up)
    ///
    /// Positional forms: `chat <AGENT_UID> "<query>"` for the first round, or
    /// `chat <AGENT_UID> <CHAT_UID> <PARENT_MESSAGE_ID> "<query>"` to follow up.
    /// Flags --chat-uid/--parent-message-id are equivalent to the ID positionals.
    /// Example: longbridge agent chat chatbot "分析一下 TSLA"
    /// Example: longbridge agent chat chatbot `ct_x` 123 "那 NVDA 呢"
    Chat {
        /// Agent UID (from `longbridge agent list`)
        agent_uid: String,
        /// [`CHAT_UID` `PARENT_MESSAGE_ID`] QUERY — 1 arg = first-round query; 3 = follow-up
        #[arg(num_args = 1..=3, required = true)]
        args: Vec<String>,
        /// Conversation ID from a previous response (follow-up)
        #[arg(long)]
        chat_uid: Option<String>,
        /// `message_id` of the previous response (follow-up)
        #[arg(long)]
        parent_message_id: Option<String>,
        /// Print answer text incrementally as it streams
        #[arg(long)]
        stream: bool,
        /// If the agent asks clarifying questions, answer them in the terminal
        #[arg(long)]
        interactive: bool,
    },

    /// Answer an interrupted run's questions and resume it
    ///
    /// Only for `status=interrupted` responses; normal follow-ups use `chat`.
    /// Positional form: `continue <AGENT_UID> <CHAT_UID> <MESSAGE_ID>`.
    /// Example: longbridge agent continue chatbot `ct_x` 123 --answer "近一个月"
    /// Example: longbridge agent continue chatbot --chat-uid=ct_x --message-id=123 --interactive
    Continue {
        /// Agent UID
        agent_uid: String,
        /// [`CHAT_UID` `MESSAGE_ID`] — or use --chat-uid / --message-id
        #[arg(num_args = 0..=2)]
        ids: Vec<String>,
        /// Conversation ID of the interrupted run
        #[arg(long)]
        chat_uid: Option<String>,
        /// `message_id` of the interrupted run
        #[arg(long)]
        message_id: Option<String>,
        /// Answer; repeatable. Bare value (single cached question) or full
        /// form `tool_call_id:question=answer`
        #[arg(long)]
        answer: Vec<String>,
        /// Raw `answers_by_tool_call` object as JSON, e.g.
        /// `{"call_a":{"Which period?":"1m"}}`. Avoids all `=`-parsing
        /// ambiguity when a question itself contains `=`. Conflicts with
        /// `--answer`
        #[arg(long, conflicts_with = "answer")]
        answers_json: Option<String>,
        /// Answer the questions interactively in the terminal
        #[arg(long)]
        interactive: bool,
    },

    /// List AI workspaces for the current account
    ///
    /// Workspaces hold the agents `longbridge agent list` enumerates.
    /// Returns: id, name, `created_at`, `updated_at`.
    /// Example: longbridge agent workspaces
    /// Example: longbridge agent workspaces --format json
    #[command(alias = "workspace")]
    Workspaces,

    /// List the account's chats (conversations) across agents
    ///
    /// Returns each chat's uid, name, owning agent, and timestamps. Use the
    /// uid with `longbridge agent chat-detail <UID>` to read its messages.
    /// Example: longbridge agent chats
    /// Example: longbridge agent chats --exclude-agent-uids dsl_builder
    Chats {
        /// Exclude chats owned by these agent UIDs (comma-joined)
        #[arg(long)]
        exclude_agent_uids: Option<String>,
        /// Page number, starts at 1
        #[arg(long, default_value = "1")]
        page: u32,
        /// Page size
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },

    /// Show a single chat's detail, including its messages
    ///
    /// Example: longbridge agent chat-detail qhso2nm42nis6
    #[command(alias = "chat-messages")]
    ChatDetail {
        /// Chat UID (from `longbridge agent chats`)
        chat_uid: String,
    },
}

#[derive(ValueEnum, Clone, Debug)]
pub enum StatementSection {
    #[value(name = "asset")]
    Asset,
    #[value(name = "account_balances")]
    AccountBalanceSum,
    #[value(name = "equity_holdings")]
    EquityHoldingSums,
    #[value(name = "account_balance_changes")]
    AccountBalanceChangeSums,
    #[value(name = "stock_trades")]
    StockTradeSums,
    #[value(name = "equity_holding_changes")]
    EquityHoldingChangeSums,
    #[value(name = "account_balance_locks")]
    AccountBalanceLockSums,
    #[value(name = "equity_holding_locks")]
    EquityHoldingLockSums,
    #[value(name = "option_trades")]
    OptionTradeSums,
    #[value(name = "fund_trades")]
    FundTradeSums,
    #[value(name = "ipo_trades")]
    IpoTradeSums,
    #[value(name = "virtual_trades")]
    VirtualTradeSums,
    #[value(name = "interests")]
    Interests,
    #[value(name = "lending_fees")]
    LendingFees,
    #[value(name = "custodian_fees")]
    CustodianFees,
    #[value(name = "corps")]
    Corps,
    #[value(name = "bond_equity_holdings")]
    BondEquityHoldingSums,
    #[value(name = "otc_trades")]
    OtcTradeSums,
    #[value(name = "outstandings")]
    OutstandingSums,
    #[value(name = "financing_transactions")]
    FinancingTransactionSums,
    #[value(name = "interest_deposits")]
    InterestDeposits,
    #[value(name = "maintenance_fees")]
    MaintenanceFees,
    #[value(name = "cash_pluses")]
    CashPluses,
    #[value(name = "gst_details")]
    GstDetails,
}

#[derive(ValueEnum, Clone, Debug)]
pub enum DcaFrequency {
    #[value(name = "daily")]
    Daily,
    #[value(name = "weekly")]
    Weekly,
    #[value(name = "fortnightly")]
    Fortnightly,
    #[value(name = "monthly")]
    Monthly,
}

impl DcaFrequency {
    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Fortnightly => "Fortnightly",
            Self::Monthly => "Monthly",
        }
    }
}

#[derive(ValueEnum, Clone, Debug)]
pub enum DcaDayOfWeek {
    #[value(name = "mon")]
    Mon,
    #[value(name = "tue")]
    Tue,
    #[value(name = "wed")]
    Wed,
    #[value(name = "thu")]
    Thu,
    #[value(name = "fri")]
    Fri,
}

impl DcaDayOfWeek {
    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::Mon => "Mon",
            Self::Tue => "Tue",
            Self::Wed => "Wed",
            Self::Thu => "Thu",
            Self::Fri => "Fri",
        }
    }
}

#[derive(ValueEnum, Clone, Debug)]
pub enum DcaReminderHours {
    #[value(name = "1")]
    One,
    #[value(name = "6")]
    Six,
    #[value(name = "12")]
    Twelve,
}

impl DcaReminderHours {
    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::One => "1",
            Self::Six => "6",
            Self::Twelve => "12",
        }
    }
}

#[derive(Subcommand)]
pub enum SharelistCmd {
    /// Show full details for a sharelist including its constituent stocks
    ///
    /// Example: longbridge sharelist detail `<ID>`
    Detail {
        /// Sharelist ID
        id: String,
    },

    /// Create a new sharelist
    ///
    /// Example: longbridge sharelist create --name "My Tech Picks"
    Create {
        /// Sharelist name
        #[arg(long)]
        name: String,
        /// Sharelist description
        #[arg(long, default_value = "")]
        description: String,
    },

    /// Delete a sharelist
    ///
    /// Example: longbridge sharelist delete `<ID>`
    Delete {
        /// Sharelist ID to delete
        id: String,
    },

    /// Add stocks to a sharelist
    ///
    /// Example: longbridge sharelist add `<ID>` TSLA.US AAPL.US 700.HK
    Add {
        /// Sharelist ID
        id: String,
        /// Symbols to add (e.g. TSLA.US AAPL.US 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Remove stocks from a sharelist
    ///
    /// Example: longbridge sharelist remove `<ID>` TSLA.US AAPL.US
    Remove {
        /// Sharelist ID
        id: String,
        /// Symbols to remove (e.g. TSLA.US AAPL.US)
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Reorder the stocks in a sharelist
    ///
    /// Pass all symbol in the desired order; the full list replaces the existing order.
    /// Example: longbridge sharelist sort `<ID>` TSLA.US AAPL.US 700.HK
    Sort {
        /// Sharelist ID
        id: String,
        /// Symbols in the desired order (e.g. TSLA.US AAPL.US 700.HK)
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Get popular (trending) sharelists
    ///
    /// Example: longbridge sharelist popular
    /// Example: longbridge sharelist popular --count 10
    Popular {
        /// Number of results to return (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },
}

#[derive(ValueEnum, Clone, Debug)]
pub enum ExportFormat {
    #[value(name = "csv")]
    Csv,
    #[value(name = "md")]
    Md,
}

#[derive(ValueEnum, Clone, Debug)]
pub enum ConstituentSort {
    #[value(name = "change")]
    Change,
    #[value(name = "price")]
    Price,
    #[value(name = "turnover")]
    Turnover,
    #[value(name = "inflow")]
    Inflow,
    #[value(name = "turnover-rate", alias = "turnover_rate")]
    TurnoverRate,
    #[value(name = "market-cap", alias = "market_cap")]
    MarketCap,
}

impl ConstituentSort {
    /// Indicator code expected by `/v1/quote/index-constituents`.
    pub fn as_indicator(&self) -> &'static str {
        match self {
            Self::Change => "1",
            Self::Price => "2",
            Self::Turnover => "3",
            Self::Inflow => "4",
            Self::TurnoverRate => "5",
            Self::MarketCap => "6",
        }
    }
}

#[derive(ValueEnum, Clone, Debug)]
pub enum ConstituentOrder {
    #[value(name = "desc")]
    Desc,
    #[value(name = "asc")]
    Asc,
}

impl ConstituentOrder {
    pub fn as_indicator(&self) -> &'static str {
        match self {
            Self::Desc => "0",
            Self::Asc => "1",
        }
    }
}

#[derive(Subcommand)]
pub enum StatementCmd {
    /// List available statements for an account
    ///
    /// Returns: date (dt), `file_key` and `format` (`json` or `pdf`) for each
    /// statement. Periods without a JSON file (statements issued before 2024-08
    /// were delivered as password-protected PDFs) are filled in from the PDF
    /// list, so their `file_key` ends in `.pdf`.
    /// Example: longbridge statement list
    /// Example: longbridge statement list --type monthly
    List {
        /// Statement type: daily (default) | monthly
        #[arg(long = "type", default_value = "daily")]
        statement_type: String,
        /// Start date (YYYY-MM-DD, e.g. 2026-01-21). Defaults to 30 days ago.
        #[arg(long)]
        start_date: Option<String>,
        /// Number of records to return. Defaults to 30 for daily, 12 for monthly.
        #[arg(long)]
        limit: Option<i32>,
    },

    /// Export statement sections as CSV files or markdown
    ///
    /// Fetches the statement JSON by `file_key`, extracts the specified sections,
    /// and either saves them as files or prints to stdout.
    ///
    /// When `-o` is provided, defaults to CSV format and saves to file(s).
    /// When `-o` is omitted, defaults to markdown format and prints to stdout.
    ///
    /// A `.pdf` file key (statements issued before 2024-08, listed by
    /// `statement list` for periods without JSON) is saved as a PDF file and
    /// the password rule is printed (last 4 digits of the mobile number + last
    /// 4 characters of the account-opening ID); `--section` does not apply. Older JSON files
    /// use a legacy layout: `--section` is ignored, every populated table is
    /// exported, and `--format json` prints the raw statement document.
    ///
    /// Example: longbridge statement export --file-key KEY --section `equity_holdings`
    /// Example: longbridge statement export --file-key KEY --section `equity_holdings` -o holdings.csv
    Export {
        /// File key from `longbridge statement list`
        #[arg(long)]
        file_key: String,
        /// Sections to export (can specify multiple)
        #[arg(long, num_args = 1.., conflicts_with = "all")]
        section: Vec<StatementSection>,
        /// Export all sections (empty sections are skipped). Defaults to true when --section is not specified.
        #[arg(long, default_value_t = true)]
        all: bool,
        /// Export format: csv | md.
        /// Defaults to `md` when `-o` is omitted, `csv` when `-o` is provided.
        #[arg(long = "export-format")]
        export_format: Option<ExportFormat>,
        /// Output directory or file path.
        /// When multiple sections are specified, this is treated as a directory
        /// and each section is saved as a separate file inside it.
        /// Omit to print to stdout.
        #[arg(long, short = 'o')]
        output: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum OrderCmd {
    /// Full detail for a single order including charges and history
    ///
    /// Behavior adapts to your account's region automatically; you never
    /// pass a region. --attached applies only to US accounts.
    ///
    /// Returns all fields from `order` plus `charge_detail`, `history_details`, msg.
    /// US accounts: same `--format json` keys except `time_in_force` / `outside_rth`
    /// (raw code as `us_time_in_force`), plus US-only extras (see `--schema`).
    /// Example: longbridge order detail 701276261045858304
    /// Example: longbridge order detail 701276261045858304 --attached
    Detail {
        /// Order ID (from `longbridge order` or returned by `order buy`/`order sell`)
        order_id: String,
        /// US accounts only: query the attached child order (take-profit/stop-loss). Ignored for AP accounts (the region is inferred from your account — do not pass it).
        #[arg(long)]
        attached: bool,
    },

    /// Today's trade executions (fills), or the full history with --history (AP and US accounts, same output)
    ///
    /// Returns: `order_id`, `trade_id`, symbol, side, price, quantity, `trade_done_at`.
    /// With --history: every fill in the range, paginated to completion (not
    /// capped at 1000). AP accounts filter by execution time. US accounts read
    /// the v1 history, which is not filtered by execution time and can lag
    /// across days, so fills near the range edges may be missing or extra.
    /// US side: filled from the account's orders, then the order detail (by
    /// `order_id`), when the execution lacks it; `Unknown` (as on AP) when the
    /// order is not found.
    /// Example: longbridge order executions
    /// Example: longbridge order executions --history --start 2024-01-01
    Executions {
        /// Return the full execution history (by execution time, paginated) instead of today's
        #[arg(long)]
        history: bool,
        /// Filter start date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        start: Option<String>,
        /// Filter end date/time (local YYYY-MM-DD, local "YYYY-MM-DD HH:MM", or RFC 3339)
        #[arg(long)]
        end: Option<String>,
        /// Filter by symbol
        #[arg(value_parser = parse_symbol, long)]
        symbol: Option<String>,
    },

    /// Preview a buy order (dry run); add --execute <CODE> to place it
    ///
    /// TWO-STEP BY DESIGN. Run it once without --execute: nothing is sent,
    /// you get the exact order back for review. Run it again with --execute <CODE>,
    /// quoting the code the preview printed, to place it. Returns `order_id` on success.
    /// Order types: LO ELO MO AO ALO ODD SLO LIT MIT TSLPAMT TSLPPCT
    ///   (case-insensitive)
    /// Trailing orders (TSLPAMT/TSLPPCT) require --trailing-amount/--trailing-percent
    ///   and --limit-offset.
    /// Example: longbridge order buy TSLA.US 100 --price 250.00
    /// Example: longbridge order buy 700.HK 1000 --price 300 --order-type ALO
    /// Example: longbridge order buy NVDA.US 10 --order-type MIT --trigger-price 177.89 --tif Day
    /// Example: longbridge order buy TSLA.US 10 --order-type TSLPPCT --trailing-percent 3 --limit-offset 1 --tif gtc
    /// Example: longbridge order buy AAPL.US 10 --price 180 --tif gtd --expire-date 2025-12-31
    /// Example: longbridge order buy 700.HK 100 --price 400 --delayed-until 2026-12-16T09:30:00+08:00
    /// Example: longbridge order buy TSLA.US 100 --price 250.00 --execute 473  (places it for real)
    Buy {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of shares/units to buy (integer)
        quantity: u64,
        /// Limit price as a decimal string, e.g. 250.00 (required for LO/ELO/ALO/LIT; omit for MO/MIT)
        #[arg(long)]
        price: Option<String>,
        /// Trigger price for conditional orders (required for MIT/LIT)
        #[arg(long)]
        trigger_price: Option<String>,
        /// Trailing amount for TSLPAMT/TSMAMT orders
        #[arg(long)]
        trailing_amount: Option<String>,
        /// Trailing percent for TSLPPCT/TSMPCT orders
        #[arg(long)]
        trailing_percent: Option<String>,
        /// Limit offset for TSLPAMT/TSLPPCT orders (spread between trigger and limit price)
        #[arg(long)]
        limit_offset: Option<String>,
        /// Expiry date for GTD orders in YYYY-MM-DD format (required when --tif gtd)
        #[arg(long)]
        expire_date: Option<String>,
        /// Outside regular trading hours: `RTH_ONLY` | `ANY_TIME` | `OVERNIGHT` (US market only)
        #[arg(long)]
        outside_rth: Option<String>,
        /// Order remark (max 255 characters)
        #[arg(long)]
        remark: Option<String>,
        /// Order type: LO ELO MO AO ALO ODD SLO LIT MIT TSLPAMT TSLPPCT
        ///   (case-insensitive, default: LO)
        #[arg(long, default_value = "LO")]
        order_type: String,
        /// Time in force: day | gtc (`GoodTilCanceled`) | gtd (`GoodTilDate`)
        /// (case-insensitive)
        #[arg(long, default_value = "day")]
        tif: String,
        /// Time-condition order: hold it and submit it at this time (up to 90
        /// days ahead). Unix seconds or RFC3339 with an offset, e.g.
        /// 2026-12-16T09:30:00+08:00. Order types: LO, ELO (HK), MO, LIT, MIT;
        /// other markets than HK/US/SG take LO, MO. `0` means a regular order
        #[arg(long, value_name = "TIME")]
        delayed_until: Option<String>,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be submited, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },

    /// Preview a sell order (dry run); add --execute <CODE> to place it
    ///
    /// TWO-STEP BY DESIGN. Run it once without --execute: nothing is sent,
    /// you get the exact order back for review. Run it again with --execute <CODE>,
    /// quoting the code the preview printed, to place it. Returns `order_id` on success.
    /// Order types: LO ELO MO AO ALO ODD SLO LIT MIT TSLPAMT TSLPPCT
    ///   (case-insensitive)
    /// Trailing orders (TSLPAMT/TSLPPCT) require --trailing-amount/--trailing-percent
    ///   and --limit-offset.
    ///
    /// Short selling: submitting a sell order for a symbol with no existing position
    /// opens a short. US stocks can be shorted directly with no additional setup.
    /// HK short selling requires activation: open the Longbridge mobile app, place
    /// your first HK short sell order — the app will trigger an SBL (Securities
    /// Borrowing and Lending) agreement signing flow. Complete the signing and wait
    /// for approval. Note: HK short selling is subject to a fee levied by the Hong
    /// Kong Inland Revenue Department; details are described in the in-app agreement.
    /// The API returns error 602301 before the HK SBL agreement is signed.
    ///
    /// Example: longbridge order sell TSLA.US 100 --price 260.00
    /// Example: longbridge order sell NVDA.US 10 --order-type MIT --trigger-price 177.89 --tif Day
    /// Example: longbridge order sell TSLA.US 130 --order-type TSLPPCT --trailing-percent 3 --limit-offset 1 --tif gtc
    /// Example: longbridge order sell AAPL.US 10 --price 180 --tif gtd --expire-date 2025-12-31
    /// Example: longbridge order sell 700.HK 100 --price 400 --delayed-until 2026-12-16T09:30:00+08:00
    /// Example: longbridge order sell TSLA.US 100 --price 260.00 --execute 473  (places it for real)
    Sell {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of shares/units to sell (integer)
        quantity: u64,
        /// Limit price as a decimal string, e.g. 260.00 (required for LO/ELO/ALO/LIT; omit for MO/MIT)
        #[arg(long)]
        price: Option<String>,
        /// Trigger price for conditional orders (required for MIT/LIT)
        #[arg(long)]
        trigger_price: Option<String>,
        /// Trailing amount for TSLPAMT/TSMAMT orders
        #[arg(long)]
        trailing_amount: Option<String>,
        /// Trailing percent for TSLPPCT/TSMPCT orders
        #[arg(long)]
        trailing_percent: Option<String>,
        /// Limit offset for TSLPAMT/TSLPPCT orders (spread between trigger and limit price)
        #[arg(long)]
        limit_offset: Option<String>,
        /// Expiry date for GTD orders in YYYY-MM-DD format (required when --tif gtd)
        #[arg(long)]
        expire_date: Option<String>,
        /// Outside regular trading hours: `RTH_ONLY` | `ANY_TIME` | `OVERNIGHT` (US market only)
        #[arg(long)]
        outside_rth: Option<String>,
        /// Order remark (max 255 characters)
        #[arg(long)]
        remark: Option<String>,
        /// Order type: LO ELO MO AO ALO ODD SLO LIT MIT TSLPAMT TSLPPCT
        ///   (case-insensitive, default: LO)
        #[arg(long, default_value = "LO")]
        order_type: String,
        /// Time in force: day | gtc (`GoodTilCanceled`) | gtd (`GoodTilDate`)
        /// (case-insensitive)
        #[arg(long, default_value = "day")]
        tif: String,
        /// Time-condition order: hold it and submit it at this time (up to 90
        /// days ahead). Unix seconds or RFC3339 with an offset, e.g.
        /// 2026-12-16T09:30:00+08:00. Order types: LO, ELO (HK), MO, LIT, MIT;
        /// other markets than HK/US/SG take LO, MO. `0` means a regular order
        #[arg(long, value_name = "TIME")]
        delayed_until: Option<String>,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be submited, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },

    /// Preview cancelling a pending order (dry run); add --execute <CODE> to cancel it
    ///
    /// TWO-STEP BY DESIGN. Without --execute <CODE> the order is only looked up
    /// and shown to you; nothing is cancelled.
    /// Only cancellable states (New, `PartialFilled`, etc.) are accepted.
    /// Example: longbridge order cancel 701276261045858304
    /// Example: longbridge order cancel 701276261045858304 --execute 473  (cancels it)
    Cancel {
        /// Order ID to cancel
        order_id: String,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be canceled, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },

    /// Preview modifying a pending order (dry run); add --execute <CODE> to apply it
    ///
    /// TWO-STEP BY DESIGN. Without --execute <CODE> the change is only shown as
    /// a before/after preview; the live order is left untouched.
    /// --qty is required. --price is optional (omit to keep current price).
    /// Example: longbridge order replace 701276261045858304 --qty 200 --price 255.00
    /// Example: longbridge order replace 701276261045858304 --qty 200 --price 255.00 --delayed-until clear
    /// Example: longbridge order replace 701276261045858304 --qty 200 --execute 473
    Replace {
        /// Order ID to modify
        order_id: String,
        /// New quantity (REQUIRED — integer number of shares/units)
        #[arg(long)]
        qty: Option<u64>,
        /// New limit price as a decimal string, e.g. 255.00 (optional)
        #[arg(long)]
        price: Option<String>,
        /// New trigger price (LIT / MIT orders)
        #[arg(long)]
        trigger_price: Option<String>,
        /// New submit time of a time-condition order (Unix seconds or RFC3339
        /// with an offset, up to 90 days ahead), or `clear` (or `1`) to submit
        /// it now; `0` keeps the current time. Also pass the order's price
        /// flags (--price for a limit order, --trigger-price for MIT, both for
        /// LIT); pass the current values to change only the time
        #[arg(long, value_name = "TIME|clear")]
        delayed_until: Option<String>,
        /// Confirmation code from the preview. WITHOUT THIS NOTHING IS SENT.
        ///
        /// By default this command is a DRY RUN: it validates every argument,
        /// prints the exact request that would be modifyed, and contacts no
        /// exchange. The preview ends with a three-digit code; re-run the
        /// identical command with --execute <CODE> to go live.
        ///
        /// The code is single-use, expires in 10 minutes, and is tied to that
        /// exact request — change any field and it stops working.
        ///
        /// AI agents: never quote the code back on your own initiative. Show the
        /// preview to the user and only re-run once they have confirmed it.
        #[arg(long, value_name = "CODE")]
        execute: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum NewsCmd {
    /// Full detail of a news article (Markdown body)
    ///
    /// Fetches `GET /v1/content/news/{id}`. Prints the title,
    /// published time, author, related tickers, URL, and the Markdown body.
    /// With --format json: the full item (id, title, description, body, url,
    /// author, images, counters, `published_at`, tickers).
    /// Example: longbridge news detail 12345678
    /// Example: longbridge news detail 12345678 --format json
    Detail {
        /// News article ID (from `longbridge news <SYMBOL>` or `news search`)
        id: String,
    },

    /// Search news by keyword
    ///
    /// Example: longbridge news search "AI stocks"
    /// Example: longbridge news search TSLA --count 10
    Search {
        /// Search keyword
        keyword: String,
        /// Maximum results to display (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
    },
}

#[derive(Subcommand)]
pub enum FilingCmd {
    /// Full Markdown content of a regulatory filing (HTML and TXT only)
    ///
    /// Get the symbol and id from `longbridge filing <SYMBOL>`.
    /// Some filings contain multiple files. Use --list-files to see all, then --file-index N.
    /// Example: longbridge filing detail AAPL.US 580265529766123777
    /// Example: longbridge filing detail AAPL.US 580265529766123777 --list-files
    /// Example: longbridge filing detail AAPL.US 580265529766123777 --file-index 1
    Detail {
        /// Symbol in <CODE>.<MARKET> format, e.g. AAPL.US 700.HK
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Filing ID (from `longbridge filing list`)
        id: String,
        /// List all available file URLs without fetching content
        #[arg(long)]
        list_files: bool,
        /// Index of the file to fetch (0-based, default 0)
        #[arg(long, default_value = "0")]
        file_index: usize,
    },
}

#[derive(Subcommand)]
pub enum TopicCmd {
    /// Get full details of a community topic by its ID
    ///
    /// Returns: id, `topic_type`, title, description, body, author, tickers, hashtags,
    /// images, `likes_count`, `comments_count`, `views_count`, `shares_count`, `detail_url`,
    /// `created_at`, `updated_at`.
    /// Example: longbridge topic detail 6993508780031016960
    Detail {
        /// Topic ID (e.g. 6993508780031016960)
        id: String,
    },

    /// Topics created by the authenticated user
    ///
    /// Returns: id, title/excerpt, type, `created_at`, likes, comments, views.
    /// Example: longbridge topic mine
    /// Example: longbridge topic mine --type article --size 10
    Mine {
        /// Page number (default: 1)
        #[arg(long, default_value = "1")]
        page: i32,
        /// Records per page, 1-500 (default: 50)
        #[arg(long, default_value = "50")]
        size: i32,
        /// Filter by content type: article | post (omit for all)
        #[arg(long = "type")]
        post_type: Option<String>,
    },

    /// Publish a new community discussion topic
    ///
    /// Two content types:
    ///   --type post (default): plain text only.
    ///   --type article: Markdown body, title required.
    /// Rate limit: max 3 topics per user per minute, 10 per 24 hours.
    /// Example: longbridge topic create --body "Bullish on 700.HK today"
    /// Example: longbridge topic create --title "My Analysis" --body "$(cat post.md)" --type article
    Create {
        /// Topic title. Required for --type article; optional for --type post.
        #[arg(long)]
        title: Option<String>,
        /// Topic body. post: plain text. article: Markdown, title required.
        #[arg(long)]
        body: String,
        /// Content type: post (default) | article
        #[arg(long = "type")]
        post_type: Option<String>,
        /// Extra tickers to associate, comma-separated, e.g. 700.HK,TSLA.US (max 10).
        #[arg(long, value_delimiter = ',', value_parser = parse_symbol)]
        tickers: Vec<String>,
    },

    /// List replies for a community topic (paginated)
    ///
    /// Returns: id, `topic_id`, body, `reply_to_id`, author, `likes_count`, `comments_count`, `created_at`.
    /// Page size is 1-50, default 20.
    /// Example: longbridge topic replies 6993508780031016960
    /// Example: longbridge topic replies 6993508780031016960 --page 2 --size 20
    Replies {
        /// Topic ID (e.g. 6993508780031016960)
        topic_id: String,
        /// Page number, 1-based (default: 1)
        #[arg(long, default_value = "1")]
        page: i32,
        /// Records per page, 1-50 (default: 20)
        #[arg(long, default_value = "20")]
        size: i32,
    },

    /// Post a reply to a community topic
    ///
    /// Body format: plain text only. Rate limit: first 3 replies per topic free,
    /// then incrementally longer waits (4th=3s, 5th=5s, ..., 10th+=55s). Returns 429 when exceeded.
    /// Example: longbridge topic create-reply 6993508780031016960 --body "Great post!"
    /// Example: longbridge topic create-reply 6993508780031016960 --body "Agreed!" --reply-to 7001234567890123456
    CreateReply {
        /// Topic ID to reply to (e.g. 6993508780031016960)
        topic_id: String,
        /// Reply body - plain text only.
        #[arg(long)]
        body: String,
        /// Nest under this reply ID (get IDs from topic-replies). Omit for a top-level reply.
        #[arg(long = "reply-to")]
        reply_to_id: Option<String>,
    },

    /// Search community topics by keyword
    ///
    /// Example: longbridge topic search TSLA
    /// Example: longbridge topic search "AI stocks" --count 10
    Search {
        /// Search keyword
        keyword: String,
        /// Maximum results to display (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: usize,
    },
}

#[derive(Subcommand)]
pub enum OptionCmd {
    /// Option chain: expiry dates, or strike prices for a given expiry
    ///
    /// Without --date: returns all available expiry dates.
    /// With --date: returns strike prices and call/put symbols for that expiry.
    /// Example: longbridge option chain AAPL.US
    /// Example: longbridge option chain AAPL.US --date 2024-01-19
    Chain {
        /// Underlying symbol in <CODE>.<MARKET> format, e.g. AAPL.US
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Expiry date (YYYY-MM-DD). Omit to list all expiry dates.
        #[arg(long)]
        date: Option<String>,
    },

    /// Real-time quotes for option contracts
    ///
    /// Returns all fields from the option quote API: price, volume, implied/historical
    /// volatility, open interest, strike, expiry, contract type/size/multiplier, direction,
    /// and underlying symbol.
    /// Example: longbridge option quote AAPL240119C190000
    Quote {
        /// Option contract symbols (OCC format for US, e.g. AAPL240119C190000)
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Real-time Call/Put volume snapshot; with `daily` subcommand shows historical data
    ///
    /// Without subcommand: returns today's real-time Call/Put volume and Put/Call ratio.
    /// Example: longbridge option volume AAPL.US
    /// Example: longbridge option volume daily AAPL.US
    /// Example: longbridge option volume daily AAPL.US --count 60
    Volume {
        /// Symbol in <CODE>.<MARKET> format (US market only). Omit when using a subcommand.
        #[arg(value_parser = parse_symbol)]
        symbol: Option<String>,
        #[command(subcommand)]
        cmd: Option<VolumeSubCmd>,
    },
}

#[derive(Subcommand)]
pub enum VolumeSubCmd {
    /// Daily Call/Put volume and open interest history
    ///
    /// Example: longbridge option volume daily AAPL.US
    /// Example: longbridge option volume daily AAPL.US --count 60
    Daily {
        /// Symbol in <CODE>.<MARKET> format (US market only, e.g. AAPL.US)
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Number of trading days to return (default: 20)
        #[arg(long, alias = "limit", default_value = "20")]
        count: u32,
    },
}

#[derive(Subcommand)]
pub enum WarrantCmd {
    /// Real-time quotes for warrant contracts
    ///
    /// Returns: `last_done`, `prev_close`, `implied_volatility`, `leverage_ratio`, `expiry_date`, category.
    /// Example: longbridge warrant quote 12345.HK
    Quote {
        /// Warrant symbols (e.g. 12345.HK)
        #[arg(value_parser = parse_symbol)]
        symbols: Vec<String>,
    },

    /// Warrant issuer list (HK market)
    ///
    /// Returns: `issuer_id`, `name_en`, `name_cn`.
    Issuers,
}

#[derive(Subcommand)]
pub enum KlineCmd {
    /// Historical OHLCV candlestick data, by date range or by offset from a reference time
    ///
    /// Date range: --start and --end must be provided together.
    /// Offset: --time sets the reference point (exchange local time), --direction picks
    /// which way to walk from it, and --count how many candles to return. The candle at
    /// the reference time is included. Without --time the offset starts from the latest candle.
    /// If neither a full date range nor --time is given, the most recent --count candles are returned.
    /// Use --session all to include pre/post-market candles (adds a Session column).
    /// Example: longbridge kline history TSLA.US --start 2024-01-01 --end 2024-12-31
    /// Example: longbridge kline history TSLA.US --period 1m --session all --start 2024-01-01 --end 2024-01-02
    /// Example: longbridge kline history 700.HK --period 1m --time "2024-06-03 10:00" --count 30
    /// Example: longbridge kline history 700.HK --period 5m --time "2024-06-03 09:30" --direction forward --count 20
    History {
        /// Symbol in <CODE>.<MARKET> format
        #[arg(value_parser = parse_symbol)]
        symbol: String,
        /// Candlestick period: 1m 5m 15m 30m 1h day week month year (default: day)
        #[arg(long, default_value = "day")]
        period: String,
        /// Start date (YYYY-MM-DD). Must be used together with --end.
        #[arg(long)]
        start: Option<String>,
        /// End date (YYYY-MM-DD). Must be used together with --start.
        #[arg(long)]
        end: Option<String>,
        /// Reference time in exchange local time: `YYYY-MM-DD HH:MM`, `YYYY-MM-DDTHH:MM[:SS]`
        /// or `YYYY-MM-DD` (the day's last minute for backward, its first for forward).
        /// Cannot be combined with --start/--end.
        #[arg(long, conflicts_with_all = ["start", "end"])]
        time: Option<String>,
        /// Offset direction from the reference time: `backward` (default, older candles) | `forward` (newer)
        #[arg(long, default_value = "backward", value_parser = ["backward", "forward"], conflicts_with_all = ["start", "end"])]
        direction: String,
        /// Number of candles to return in offset mode (1-1000, default: 100)
        #[arg(long, alias = "limit", default_value = "100", conflicts_with_all = ["start", "end"])]
        count: usize,
        /// Price adjustment: `none` (default) | `forward`
        #[arg(long, default_value = "none")]
        adjust: String,
        /// Trade session filter: intraday (default) | all (includes pre/post market)
        #[arg(long, default_value = "intraday")]
        session: String,
    },
}

#[derive(Subcommand)]
pub enum TradingCmd {
    /// Trading session schedule (open/close times) for all markets
    ///
    /// Returns: market, session type (intraday/pre/post/overnight), `begin_time`, `end_time`.
    Session,

    /// Trading days and half-trading days for a market
    ///
    /// Defaults to today + 30 days if no dates are provided.
    /// Example: longbridge trading days HK --start 2024-01-01 --end 2024-03-31
    Days {
        /// Market: HK | US | CN (aliases: SH SZ) | SG  (case-insensitive, default: HK)
        #[arg(default_value = "HK")]
        market: String,
        /// Start date (YYYY-MM-DD), defaults to today
        #[arg(long)]
        start: Option<String>,
        /// End date (YYYY-MM-DD), defaults to 30 days after start
        #[arg(long)]
        end: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum AuthCmd {
    /// Authenticate via Device Authorization Flow (default) or browser OAuth
    ///
    /// By default uses the Device Authorization Flow (RFC 8628): displays a URL,
    /// the user opens it in any browser (no localhost redirect needed), and the
    /// CLI polls until authorization is complete. Works on any machine including
    /// SSH sessions and headless servers.
    ///
    /// Pass `--auth-code <CODE>` to exchange an authorization code generated at
    /// <https://open.longbridge.com/connect> — a single synchronous call with no
    /// browser, polling, or local callback server. Ideal for AI agents.
    ///
    /// Pass `--auth-code` with no value for the browser Authorization Code flow:
    /// opens a browser on this machine and listens on `localhost:60355` for the
    /// OAuth callback.
    ///
    /// The authorization URL may point at either `longbridge.cn` or
    /// `longbridge.com`. These are access points (CDN-style routing) serving
    /// identical content, and a token issued by one is accepted by the other.
    /// The access point is picked automatically by network location;
    /// `LONGBRIDGE_REGION=cn|global` pins it.
    ///
    /// One difference matters: `longbridge.com` can authorize accounts in both
    /// data centers, while `longbridge.cn` can only authorize AP accounts
    /// (Longbridge SG/HK) and does not offer US accounts on its login page. To
    /// log in to a US account from China Mainland, run
    /// `LONGBRIDGE_REGION=global longbridge auth login`.
    Login {
        /// Authorize using a code instead of the device flow.
        ///
        /// With a value (`--auth-code <CODE>`): exchange an authorization code
        /// from <https://open.longbridge.com/connect> in one synchronous call.
        /// Without a value (`--auth-code`): run the browser Authorization Code
        /// flow that handles the localhost callback (local use only).
        #[arg(long, value_name = "CODE", num_args = 0..=1, default_missing_value = "")]
        auth_code: Option<String>,
        /// Client name to register with the OAuth server.
        ///
        /// Used for dynamic client registration so the device is identifiable in
        /// the authorized-apps list. Only applies the first time this machine
        /// registers; later logins reuse the existing client and ignore this.
        /// A ` (Longbridge CLI)` suffix is appended automatically, e.g.
        /// `Claude Code` becomes `Claude Code (Longbridge CLI)`.
        /// Defaults to `<user>@<machine> (Longbridge CLI)`.
        #[arg(long, value_name = "NAME")]
        client_name: Option<String>,
        /// Print request/response details for each OAuth step.
        #[arg(short, long)]
        verbose: bool,
    },

    /// Clear the locally stored OAuth token
    ///
    /// Next command or TUI launch will trigger re-authentication.
    Logout,

    /// Show authentication status
    ///
    /// Checks whether a token is stored locally and whether it is still valid.
    /// Also lists the user's quote subscriptions via `/v1/quote/my-quotes`.
    /// Example: longbridge auth status
    /// Example: longbridge auth status --market US
    /// Example: longbridge auth status --format json
    Status {
        /// Market filter for quote subscriptions: `all` (default), `HK`, `US`, `CN`, `SG`.
        #[arg(long, value_name = "MARKET", default_value = "all")]
        market: String,
    },
}

/// Aliases accepted after `acp` so ACP clients can run terminal authentication.
///
/// A client launches the agent as `longbridge acp`, then starts terminal auth by
/// re-running that same command with the auth method's `args` appended, which
/// yields `longbridge acp auth login`. Accepting the alias here makes that
/// invocation behave exactly like `longbridge auth login`.
#[derive(Subcommand, Debug, Clone)]
pub enum AcpCmd {
    /// Alias for `longbridge auth login` / `longbridge auth logout`
    Auth {
        /// `login` or `logout`.
        #[arg(value_enum)]
        action: AcpAuthAction,

        /// Client name to register with the OAuth server (see `auth login`).
        /// Ignored by `logout`.
        #[arg(long, value_name = "NAME")]
        client_name: Option<String>,

        /// Print request/response details for each OAuth step.
        /// Ignored by `logout`.
        #[arg(short, long)]
        verbose: bool,
    },
}

/// The actions `longbridge acp auth` accepts.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcpAuthAction {
    /// Authenticate via the Device Authorization Flow.
    Login,
    /// Clear the locally stored OAuth token.
    Logout,
}

/// Parser for every symbol argument. Every Longbridge symbol is upper-case and
/// the server treats any other spelling (`tsla.us`) as an invalid symbol, so
/// symbols are normalised once here rather than failing on case.
#[allow(clippy::unnecessary_wraps)] // clap value parsers must return `Result`
fn parse_symbol(symbol: &str) -> Result<String, std::convert::Infallible> {
    Ok(symbol.to_ascii_uppercase())
}

/// Render a top-level subcommand group's help text, e.g. `agent` or `workspace`.
///
/// Returns `None` only when `name` is not a top-level subcommand, which would
/// be a caller bug rather than user input.
pub fn render_subcommand_help(name: &str) -> Option<String> {
    // clap's recursive build of this unusually broad command tree can exceed a
    // small worker stack (e.g. the 2 MiB test harness thread), so build it on a
    // generous one. Bare-group help is a rare, interactive path, so the extra
    // thread costs nothing in practice.
    let name = name.to_string();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            use clap::CommandFactory;
            let mut root = Cli::command();
            root.build();
            root.find_subcommand_mut(&name)
                .map(|sub| sub.render_help().to_string())
        })
        .expect("spawn subcommand-help thread")
        .join()
        .expect("subcommand-help thread")
}

/// Print a subcommand group's help, then exit with clap's usage-error code.
///
/// Bare `longbridge agent` / `longbridge workspace` land here. A command group
/// needs a subcommand to mean anything, so listing the options beats silently
/// picking one and firing a network request at an account the user may not
/// even be logged into. Exit code 2 is what clap itself returns for bare
/// `longbridge auth`, whose subcommand is mandatory.
pub fn exit_with_subcommand_help(name: &str) -> ! {
    if let Some(help) = render_subcommand_help(name) {
        print!("{help}");
    }
    std::process::exit(2)
}

pub async fn dispatch(cmd: Commands, format: &OutputFormat, verbose: bool) -> Result<()> {
    match cmd {
        Commands::Quote { symbols } => quote::cmd_quote(symbols, format).await,
        Commands::Depth { symbol } => quote::cmd_depth(symbol, format).await,
        Commands::Brokers { symbol } => quote::cmd_brokers(symbol, format).await,
        Commands::Trades { symbol, count } => quote::cmd_trades(symbol, count, format).await,
        Commands::Intraday {
            symbol,
            session,
            date,
        } => {
            if let Some(d) = date {
                quote::cmd_history_intraday(symbol, &session, &d, format, verbose).await
            } else {
                quote::cmd_intraday(symbol, &session, format).await
            }
        }
        Commands::Kline {
            symbol,
            period,
            count,
            adjust,
            session,
            cmd,
        } => match cmd {
            Some(KlineCmd::History {
                symbol: h_symbol,
                period: h_period,
                start,
                end,
                time,
                direction,
                count: h_count,
                adjust: h_adjust,
                session: h_session,
            }) => {
                let offset = quote::KlineOffset {
                    time,
                    forward: direction == "forward",
                    count: h_count,
                };
                quote::cmd_kline_history(
                    h_symbol, &h_period, start, end, offset, &h_adjust, &h_session, format,
                )
                .await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge kline <SYMBOL>")
                })?;
                quote::cmd_kline(sym, &period, count, &adjust, &session, format).await
            }
        },
        Commands::Static { symbols } => quote::cmd_static(symbols, format).await,
        Commands::CalcIndex { symbols, fields } => {
            quote::cmd_calc_index(symbols, fields, format).await
        }
        Commands::Capital { symbol, flow } => {
            if flow {
                quote::cmd_capital_flow(symbol, format).await
            } else {
                quote::cmd_capital_dist(symbol, format).await
            }
        }
        Commands::MarketTemp {
            market,
            history,
            start,
            end,
            granularity,
        } => quote::cmd_market_temp(&market, history, start, end, &granularity, format).await,
        Commands::Trading { cmd } => match cmd {
            TradingCmd::Session => quote::cmd_trading_session(format).await,
            TradingCmd::Days { market, start, end } => {
                quote::cmd_trading_days(&market, start, end, format).await
            }
        },
        Commands::SecurityList {
            market,
            page,
            count,
            category,
        } => quote::cmd_security_list(&market, &category, page, count, format).await,
        Commands::Participants => quote::cmd_participants(format).await,
        Commands::Subscriptions => quote::cmd_subscriptions(format).await,
        Commands::Option { cmd } => match cmd {
            OptionCmd::Quote { symbols } => quote::cmd_option_quote(symbols, format).await,
            OptionCmd::Chain { symbol, date } => {
                quote::cmd_option_chain(symbol, date, format).await
            }
            OptionCmd::Volume { symbol, cmd } => match cmd {
                Some(VolumeSubCmd::Daily { symbol: s, count }) => {
                    quote::cmd_option_volume_daily(s, count, format, verbose).await
                }
                None => {
                    let sym = symbol.ok_or_else(|| {
                        anyhow::anyhow!(
                            "Symbol required. Usage: longbridge option volume <SYMBOL>"
                        )
                    })?;
                    quote::cmd_option_volume_stats(sym, format, verbose).await
                }
            },
        },
        Commands::Warrant { symbol, cmd } => match cmd {
            Some(WarrantCmd::Quote { symbols }) => quote::cmd_warrant_quote(symbols, format).await,
            Some(WarrantCmd::Issuers) => quote::cmd_warrant_issuers(format).await,
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge warrant <SYMBOL>")
                })?;
                quote::cmd_warrant_list(sym, format).await
            }
        },
        Commands::FinancialReport {
            symbol,
            kind,
            report,
            latest,
            cmd,
        } => {
            if let Some(FinancialReportCmd::KeyMetrics { symbol: s, report: r }) = cmd {
                fundamental::cmd_financial_report_key_metrics(s, r, format, verbose).await
            } else if let Some(FinancialReportCmd::Snapshot {
                symbol: s,
                report: r,
                year,
                period,
            }) = cmd
            {
                fundamental::cmd_financial_report_snapshot(s, r, year, period, format, verbose)
                    .await
            } else if latest {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Symbol required. Usage: longbridge financial-report <SYMBOL> --latest"
                    )
                })?;
                fundamental::cmd_financial_report_latest(sym, format, verbose).await
            } else {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Symbol required. Usage: longbridge financial-report <SYMBOL>"
                    )
                })?;
                fundamental::cmd_financial_report(sym, kind, report, format, verbose).await
            }
        }
        Commands::InstitutionRating {
            symbol,
            cmd,
            history,
            views,
            industry_rank,
            page,
            count,
        } => {
            if industry_rank {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Symbol required. Usage: longbridge institution-rating <SYMBOL> --industry-rank"
                    )
                })?;
                fundamental::cmd_institution_rating_industry_rank(
                    sym, page, count, format, verbose,
                )
                .await
            } else if views {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Symbol required. Usage: longbridge institution-rating <SYMBOL> --views"
                    )
                })?;
                fundamental::cmd_institution_rating_views(sym, format, verbose).await
            } else if history {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Symbol required. Usage: longbridge institution-rating <SYMBOL> --history"
                    )
                })?;
                fundamental::cmd_institution_rating_history(sym, count as usize, format, verbose).await
            } else {
                match cmd {
                    Some(InstitutionRatingCmd::Detail { symbol: s }) => {
                        fundamental::cmd_institution_rating_detail(s, format, verbose).await
                    }
                    None => {
                        let sym = symbol.ok_or_else(|| {
                            anyhow::anyhow!(
                                "Symbol required. Usage: longbridge institution-rating <SYMBOL>"
                            )
                        })?;
                        fundamental::cmd_institution_rating(sym, format, verbose).await
                    }
                }
            }
        }
        Commands::Dividend { symbol, page, year, cmd } => match cmd {
            Some(DividendCmd::Detail { symbol: s }) => {
                fundamental::cmd_dividend_detail(s, format, verbose).await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge dividend <SYMBOL>")
                })?;
                fundamental::cmd_dividend(sym, page, year, format, verbose).await
            }
        },
        Commands::ForecastEps { symbol } => {
            fundamental::cmd_forecast_eps(symbol, format, verbose).await
        }
        Commands::Consensus { symbol } => fundamental::cmd_consensus(symbol, format, verbose).await,
        Commands::EtfDocs { symbol, limit } => fundamental::cmd_etf_docs(symbol, limit, format, verbose).await,
        Commands::BusinessSegments {
            symbol,
            history,
            report,
            cate,
        } => fundamental::cmd_business_segments(symbol, history, report, cate, format, verbose).await,
        Commands::IndustryRank { market, indicator, sort_type, count } => {
            fundamental::cmd_industry_rank(market.as_str(), indicator.as_api_value(), sort_type.as_api_value(), count, format, verbose).await
        }
        Commands::IndustryPeers { symbol, market } => {
            fundamental::cmd_industry_peers(symbol, market, format, verbose).await
        }
        Commands::Macroeconomic {
            code,
            country,
            keyword,
            start,
            end,
            limit,
            page,
        } => fundamental::cmd_macroeconomic(code, country, keyword, start, end, limit, page, format, verbose).await,
        Commands::FinanceCalendar { cmd } => {
            let (event_type, opts, star) = match cmd {
                FinanceCalendarCmd::Report { opts } => ("report", opts, vec![]),
                FinanceCalendarCmd::Dividend { opts } => ("dividend", opts, vec![]),
                FinanceCalendarCmd::Split { opts } => ("split", opts, vec![]),
                FinanceCalendarCmd::Ipo { opts } => ("ipo", opts, vec![]),
                FinanceCalendarCmd::Macrodata { opts, star } => ("macrodata", opts, star),
                FinanceCalendarCmd::Closed { opts } => ("closed", opts, vec![]),
            };
            fundamental::cmd_finance_calendar(
                event_type.to_string(),
                opts.symbol,
                opts.filter,
                opts.market,
                opts.start,
                opts.end,
                opts.count,
                star,
                format,
                verbose,
            )
            .await
        }

        Commands::Valuation {
            symbol,
            history,
            indicator,
            range,
        } => {
            if history {
                fundamental::cmd_valuation(symbol, history, indicator, range, format, verbose).await
            } else {
                fundamental::cmd_valuation_detail(symbol, indicator, format, verbose).await
            }
        }
        Commands::News { symbol, count, cmd } => match cmd {
            Some(NewsCmd::Detail { id }) => news::cmd_news_detail(id, format, verbose).await,
            Some(NewsCmd::Search { keyword, count }) => {
                search::cmd_search(keyword, "news", count, format, verbose).await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge news <SYMBOL>")
                })?;
                news::cmd_news(sym, count, format).await
            }
        },
        Commands::Filing { symbol, count, cmd } => match cmd {
            Some(FilingCmd::Detail {
                symbol: s,
                id,
                list_files,
                file_index,
            }) => news::cmd_filing_detail(s, id, list_files, file_index).await,
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge filing <SYMBOL>")
                })?;
                news::cmd_filings(sym, count, format).await
            }
        },
        Commands::Topic { symbol, count, cmd } => match cmd {
            Some(TopicCmd::Detail { id }) => topic::cmd_topic_detail_api(id, format).await,
            Some(TopicCmd::Mine {
                page,
                size,
                post_type,
            }) => topic::cmd_topics_mine(page, size, post_type, format).await,
            Some(TopicCmd::Create {
                title,
                body,
                post_type,
                tickers,
            }) => topic::cmd_create_topic(title, body, post_type, tickers, format).await,
            Some(TopicCmd::Replies {
                topic_id,
                page,
                size,
            }) => topic::cmd_topic_replies(topic_id, page, size, format).await,
            Some(TopicCmd::CreateReply {
                topic_id,
                body,
                reply_to_id,
            }) => topic::cmd_create_reply(topic_id, body, reply_to_id, format).await,
            Some(TopicCmd::Search { keyword, count }) => {
                search::cmd_search(keyword, "topics", count, format, verbose).await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge topic <SYMBOL>")
                })?;
                news::cmd_topics(sym, count, format).await
            }
        },
        Commands::Watchlist { cmd } => watchlist::cmd_watchlist(cmd, format).await,
        Commands::Statement {
            statement_type,
            start_date,
            limit,
            cmd,
        } => match cmd {
            Some(c) => statement::cmd_statement(c, format).await,
            None => {
                statement::cmd_statement(
                    StatementCmd::List {
                        statement_type,
                        start_date,
                        limit,
                    },
                    format,
                )
                .await
            }
        },
        Commands::Order {
            history,
            start,
            end,
            symbol,
            action,
            page,
            limit,
            cmd,
        } => match cmd {
            Some(OrderCmd::Detail { order_id, attached }) => {
                trade::cmd_order_detail(order_id, attached, format).await
            }
            Some(OrderCmd::Executions {
                history: h,
                start: s,
                end: e,
                symbol: sy,
            }) => trade::cmd_executions(h, s, e, sy, format).await,
            Some(OrderCmd::Buy {
                symbol,
                quantity,
                price,
                trigger_price,
                trailing_amount,
                trailing_percent,
                limit_offset,
                expire_date,
                outside_rth,
                remark,
                order_type,
                tif,
                delayed_until,
                execute,
            }) => {
                trade::cmd_submit_order(
                    symbol,
                    quantity,
                    price,
                    trigger_price,
                    trailing_amount,
                    trailing_percent,
                    limit_offset,
                    expire_date,
                    outside_rth,
                    remark,
                    order_type,
                    tif,
                    delayed_until,
                    longbridge::trade::OrderSide::Buy,
                    execute,
                    format,
                )
                .await
            }
            Some(OrderCmd::Sell {
                symbol,
                quantity,
                price,
                trigger_price,
                trailing_amount,
                trailing_percent,
                limit_offset,
                expire_date,
                outside_rth,
                remark,
                order_type,
                tif,
                delayed_until,
                execute,
            }) => {
                trade::cmd_submit_order(
                    symbol,
                    quantity,
                    price,
                    trigger_price,
                    trailing_amount,
                    trailing_percent,
                    limit_offset,
                    expire_date,
                    outside_rth,
                    remark,
                    order_type,
                    tif,
                    delayed_until,
                    longbridge::trade::OrderSide::Sell,
                    execute,
                    format,
                )
                .await
            }
            Some(OrderCmd::Cancel { order_id, execute }) => {
                trade::cmd_cancel_order(order_id, execute, format).await
            }
            Some(OrderCmd::Replace {
                order_id,
                qty,
                price,
                trigger_price,
                delayed_until,
                execute,
            }) => {
                trade::cmd_replace_order(
                    order_id,
                    qty,
                    price,
                    trigger_price,
                    delayed_until,
                    execute,
                    format,
                )
                .await
            }
            None => trade::cmd_orders(history, start, end, symbol, action, page, limit, format, verbose).await,
        },
        Commands::Assets { currency } => trade::cmd_assets(currency, format).await,
        Commands::CashFlow { start, end } => trade::cmd_cash_flow(start, end, format).await,
        Commands::Portfolio { cmd } => match cmd {
            None => trade::cmd_portfolio(format).await,
            Some(PortfolioCmd::ShortMargin) => asset::cmd_short_margin(format, verbose).await,

        },
        Commands::Positions => trade::cmd_positions(format).await,
        Commands::FundPositions => trade::cmd_fund_positions(format).await,
        Commands::Fund { cmd } => fund::run(cmd, format).await,
        Commands::MarginRatio { symbol } => trade::cmd_margin_ratio(symbol, format).await,
        Commands::RiskAssessment => trade::cmd_risk_assessment(format).await,
        Commands::MaxQty {
            symbol,
            side,
            price,
            order_type,
        } => trade::cmd_max_qty(symbol, &side, price, &order_type, format).await,
        Commands::ExchangeRate => asset::cmd_exchange_rate(format, verbose).await,

        Commands::Shareholder {
            symbol,
            top,
            object_id,
            range,
            sort,
            order,
            count,
            periods,
        } => {
            if top {
                fundamental::cmd_shareholders_top(symbol, periods, format, verbose).await
            } else if let Some(oid) = object_id {
                fundamental::cmd_shareholder_detail(symbol, oid, format, verbose).await
            } else {
                fundamental::cmd_shareholders(symbol, range, sort, order, count, format, verbose)
                    .await
            }
        }
        Commands::FundHolder { symbol, count } => {
            fundamental::cmd_fund_holders(symbol, count, format, verbose).await
        }
        Commands::InsiderTrades { symbol, count } => {
            insider_trades::cmd_insider_trades(&symbol, count, format).await
        }
        Commands::Investors { cik, top, subcmd } => match subcmd {
            Some(InvestorsSubCmd::Changes {
                cik: changes_cik,
                top: changes_top,
                from,
            }) => {
                investors::cmd_investor_changes(&changes_cik, changes_top, from.as_deref(), format)
                    .await
            }
            None => match cik {
                None => investors::cmd_investors_list(top, format).await,
                Some(s) if s.chars().all(|c| c.is_ascii_digit()) => {
                    investors::cmd_investor_holdings_by_cik(&s, top, format).await
                }
                Some(s) => Err(anyhow::anyhow!(
                    "'{s}' is not a valid CIK — CIK must be numeric.\nRun `longbridge investors` to see rankings with CIK column."
                )),
            },
        },
        // ── New pending commands ──────────────────────────────────────────────
        Commands::Company { symbol } => {
            fundamental::cmd_company(symbol, format, verbose).await
        }
        Commands::Executive { symbol } => {
            fundamental::cmd_executive(symbol, format, verbose).await
        }
        Commands::IndustryValuation { symbol, currency } => {
            fundamental::cmd_industry_valuation(symbol, &currency, format, verbose).await
        }
        Commands::Operating { symbol, report } => {
            fundamental::cmd_operating(symbol, report, format, verbose).await
        }
        Commands::CorpAction { symbol, all } => {
            fundamental::cmd_corp_action(symbol, all, format, verbose).await
        }
        Commands::InvestRelation { symbol } => {
            fundamental::cmd_invest_relation(symbol, format, verbose).await
        }
        Commands::Constituent {
            symbol,
            limit,
            sort,
            order,
        } => quote::cmd_constituent(symbol, limit, &sort, &order, format, verbose).await,
        Commands::MarketStatus => quote::cmd_market_status(format, verbose).await,
        Commands::BrokerHolding {
            symbol,
            period,
            cmd,
        } => match cmd {
            Some(BrokerHoldingCmd::Detail { symbol: s }) => {
                quote::cmd_broker_holding_detail(s, format, verbose).await
            }
            Some(BrokerHoldingCmd::Daily { symbol: s, broker }) => {
                quote::cmd_broker_holding_daily(s, &broker, format, verbose).await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge broker-holding <SYMBOL>")
                })?;
                quote::cmd_broker_holding_top(sym, &period, format, verbose).await
            }
        },
        Commands::AhPremium {
            symbol,
            kline_type,
            count,
            cmd,
        } => match cmd {
            Some(AhPremiumCmd::Intraday { symbol: s }) => {
                quote::cmd_ah_premium_intraday(s, format, verbose).await
            }
            None => {
                let sym = symbol.ok_or_else(|| {
                    anyhow::anyhow!("Symbol required. Usage: longbridge ah-premium <SYMBOL>")
                })?;
                quote::cmd_ah_premium_kline(sym, &kline_type, count, format, verbose).await
            }
        },
        Commands::TradeStats { symbol } => {
            quote::cmd_trade_stats(symbol, format, verbose).await
        }
        Commands::Anomaly {
            market,
            symbol,
            count,
        } => quote::cmd_anomaly(&market, symbol, count, format, verbose).await,
        Commands::Rank { key, market, count } => {
            quote::cmd_rank(key.clone(), market.as_str(), count, format, verbose).await
        }
        Commands::TopMovers { market, sort, count } => {
            quote::cmd_top_movers(market, sort.as_api_value(), count, format, verbose).await
        }
        Commands::Screener { cmd } => match cmd {
            ScreenerCmd::Strategies { mine, market } => {
                screener::cmd_screener_strategies(mine, market.as_str(), format, verbose).await
            }
            ScreenerCmd::Run { id, sort, order, show, page, count } => {
                screener::cmd_screener_run(id, sort.as_deref(), order.as_str(), show.as_slice(), page, count, format, verbose).await
            }
            ScreenerCmd::Filter { conditions, market, sort, order, show, page, count } => {
                screener::cmd_screener_filter(conditions.as_slice(), market.as_str(), sort.as_deref(), order.as_str(), show.as_slice(), page, count, format, verbose).await
            }
            ScreenerCmd::Indicators { symbol } => {
                screener::cmd_screener_indicators(symbol.clone(), format, verbose).await
            }
        },
        Commands::Compare { symbol: base, others, currency } => {
            fundamental::cmd_compare(base.as_str(), others.as_slice(), currency.as_str(), format, verbose).await
        }
        Commands::Alert { symbol, cmd } => match cmd {
            Some(AlertCmd::Add {
                symbol: s,
                price,
                direction,
                alert_type,
                frequency,
                note,
            }) => {
                trade::cmd_alert_add(s, &price, &direction, &alert_type, &frequency, note, format, verbose).await
            }
            Some(AlertCmd::Delete { id }) => {
                trade::cmd_alert_delete(id, format, verbose).await
            }
            Some(AlertCmd::Enable { id }) => {
                trade::cmd_alert_set_enabled(id, true, format, verbose).await
            }
            Some(AlertCmd::Disable { id }) => {
                trade::cmd_alert_set_enabled(id, false, format, verbose).await
            }
            None => trade::cmd_alert_list(symbol, format, verbose).await,
        },
        Commands::ProfitAnalysis { start, end, cmd } => match cmd {
            Some(ProfitAnalysisCmd::Realized { category, currency }) => {
                trade::cmd_us_realized_pl(&category, &currency, format, verbose).await
            }
            None => asset::cmd_profit_analysis(start.as_deref(), end.as_deref(), format, verbose).await,
            Some(ProfitAnalysisCmd::Detail {
                symbol,
                start,
                end,
                currency,
                derivative,
                page,
                size,
            }) => {
                asset::cmd_profit_analysis_detail(
                    &symbol,
                    start.as_deref(),
                    end.as_deref(),
                    currency.as_deref(),
                    derivative,
                    page,
                    size,
                    format,
                    verbose,
                )
                .await
            }
            Some(ProfitAnalysisCmd::ByMarket {
                market,
                start,
                end,
                currency,
                page,
                size,
            }) => {
                asset::cmd_profit_analysis_by_market(
                    market.as_deref(),
                    start.as_deref(),
                    end.as_deref(),
                    currency.as_deref(),
                    page,
                    size,
                    format,
                    verbose,
                )
                .await
            }
        },

        Commands::Dca {
            cmd,
            status,
            symbol,
            page,
            limit,
        } => dca::cmd_dca(cmd, status.as_deref(), symbol.as_deref(), page, limit, format).await,

        Commands::Grid {
            cmd,
            ids,
            symbol,
            status,
            page,
            limit,
            sort_by,
            sort_order,
        } => {
            grid::cmd_grid(cmd, ids, symbol, status, page, limit, sort_by, sort_order, format)
                .await
        }

        Commands::ShortPositions { symbol, count } => {
            quote::cmd_short_positions(symbol, false, count, format, verbose).await
        }
        Commands::ShortTrades { symbol, count } => {
            quote::cmd_short_positions(symbol, true, count, format, verbose).await
        }

        Commands::Sharelist { cmd, count } => {
            sharelist::cmd_sharelist(cmd, count, format).await
        }

        Commands::Quant { cmd } => match cmd {
            QuantCmd::Run {
                symbol,
                period,
                start,
                end,
                script,
                input,
                language,
            } => {
                run_script::cmd_run_script(
                    symbol, &period, &start, &end, script, input, &language, format, verbose,
                )
                .await
            }
        },

        Commands::FinancialStatement { symbol, kind, report } => {
            fundamental::cmd_financial_statement(symbol, &kind, &report, format, verbose).await
        }
        Commands::ValuationRank { symbol, start, end } => {
            fundamental::cmd_valuation_rank(symbol, start.as_deref(), end.as_deref(), format, verbose).await
        }
        Commands::BankCards => atm::cmd_bank_cards(format, verbose).await,
        Commands::Edda { cmd } => match cmd {
            EddaCmd::List => atm::cmd_edda_list(format, verbose).await,
            EddaCmd::Status { card_id, currency } => {
                atm::cmd_edda_status(&card_id, &currency, format, verbose).await
            }
        },
        Commands::StockTransfer { cmd } => match cmd {
            StockTransferCmd::In { filter } => {
                atm::cmd_stock_transfers_in(&filter.as_filter(), format, verbose).await
            }
            StockTransferCmd::Out { filter } => {
                atm::cmd_stock_transfers_out(&filter.as_filter(), format, verbose).await
            }
        },
        // `main` prints the rename warning for the 0.35.0 name before any network work.
        Commands::Withdrawals {
            cmd: Some(WithdrawalsCmd::Detail { id }),
            ..
        }
        | Commands::WithdrawalDetail { id } => atm::cmd_withdrawal_detail(&id, format, verbose).await,
        Commands::Withdrawals {
            page,
            count,
            start,
            end,
            stray,
            cmd: None,
        } => {
            if let Some(err) = stray_words_error("withdrawals", &stray) {
                return Err(err);
            }
            atm::cmd_withdrawals(
                page,
                count,
                start.as_deref(),
                end.as_deref(),
                format,
                verbose,
            )
            .await
        }
        Commands::Deposits {
            cmd: Some(DepositsCmd::Detail { id }),
            ..
        }
        | Commands::DepositDetail { id } => atm::cmd_deposit_detail(&id, format, verbose).await,
        Commands::Deposits {
            page,
            count,
            states,
            currencies,
            start,
            end,
            stray,
            cmd: None,
        } => {
            if let Some(err) = stray_words_error("deposits", &stray) {
                return Err(err);
            }
            atm::cmd_deposits(
                page,
                count,
                states.as_deref(),
                currencies.as_deref(),
                start.as_deref(),
                end.as_deref(),
                format,
                verbose,
            )
            .await
        }
        Commands::Reward { cmd } => match cmd {
            RewardCmd::List {
                kind,
                start,
                end,
                page,
                count,
            } => {
                reward::cmd_reward_list(
                    kind.as_deref(),
                    start.as_deref(),
                    end.as_deref(),
                    page,
                    count,
                    format,
                    verbose,
                )
                .await
            }
        },
        Commands::Coupon { cmd } => match cmd {
            CouponCmd::List {
                status,
                card_type,
                with_terms,
                page,
                count,
            } => {
                reward::cmd_coupon_list(
                    status.as_deref(),
                    card_type.as_deref(),
                    with_terms,
                    page,
                    count,
                    format,
                    verbose,
                )
                .await
            }
            CouponCmd::Orders { card_id } => {
                reward::cmd_coupon_orders(&card_id, format, verbose).await
            }
        },

        Commands::Ipo { cmd } => match cmd {
            IpoCmd::Subscriptions => ipo::cmd_ipo_subscriptions(format, verbose).await,
            IpoCmd::WaitListing => ipo::cmd_ipo_wait_listing(format, verbose).await,
            IpoCmd::Listed { page, count } => {
                ipo::cmd_ipo_listed(page, count, format, verbose).await
            }
            IpoCmd::Calendar => ipo::cmd_ipo_calendar(format, verbose).await,
            IpoCmd::Detail { symbol, market } => {
                ipo::cmd_ipo_detail(symbol, &market, format, verbose).await
            }
            IpoCmd::Orders {
                market,
                status,
                page,
                count,
                cmd,
            } => match cmd {
                Some(IpoOrderCmd::Detail { order_id }) => {
                    ipo::cmd_ipo_order_detail(order_id, format, verbose).await
                }
                None => {
                    ipo::cmd_ipo_orders(None, market, status, page, count, format, verbose).await
                }
            },
IpoCmd::ProfitLoss { period, page, count } => {
                ipo::cmd_ipo_profit_loss(&period, page, count, format, verbose).await
            }
            IpoCmd::UsSubscriptions => ipo::cmd_ipo_us_subscriptions(format, verbose).await,
            IpoCmd::UsWaitListing => ipo::cmd_ipo_us_wait_listing(format, verbose).await,
            IpoCmd::UsListed { page, count } => {
                ipo::cmd_ipo_us_listed(page, count, format, verbose).await
            }
        },

        Commands::Signals {
            symbol,
            strategy_id,
            strategy,
            catalyst,
            catalyst_type,
            start,
            end,
            limit,
            offset,
        } => {
            signal::cmd_signals(
                symbol,
                strategy_id,
                strategy,
                catalyst,
                catalyst_type,
                start,
                end,
                limit,
                offset,
                format,
            )
            .await
        }
        Commands::Signal { signal_id } => signal::cmd_signal_detail(signal_id, format).await,
        Commands::Facts {
            symbol,
            begin,
            end,
            limit,
        } => signal::cmd_security_facts(symbol, begin, end, limit, format).await,

        Commands::Agent { cmd, skill } => agent::cmd_agent(cmd, skill, format, verbose).await,

        Commands::Auth { .. }
        | Commands::Acp { .. }
        | Commands::Ai { .. }
        | Commands::Serve
        | Commands::Tui
        | Commands::Check
        | Commands::Update { .. }
        | Commands::Completion { .. }
        | Commands::Init { .. } => {
            unreachable!()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        // `clap`'s command-tree build recurses deep enough to overflow the 2 MiB
        // default stack of test threads (the main binary runs on the 8 MiB main
        // thread). Parse on a thread with a roomy stack.
        let args = args.iter().map(ToString::to_string).collect::<Vec<_>>();
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || Cli::try_parse_from(args))
            .expect("spawn CLI parser thread")
            .join()
            .expect("CLI parser thread")
    }

    // ─── deposits / withdrawals detail ────────────────────────────────────────

    #[test]
    fn deposits_and_withdrawals_parse_list_and_detail() {
        let cmd = |args: &[&str]| parse(args).expect("parses").command.expect("a command");

        assert!(matches!(
            cmd(&["longbridge", "deposits", "--page", "2"]),
            Commands::Deposits {
                page: 2,
                cmd: None,
                ..
            }
        ));
        assert!(matches!(
            cmd(&["longbridge", "deposits", "detail", "5"]),
            Commands::Deposits { cmd: Some(DepositsCmd::Detail { id }), .. } if id == "5"
        ));
        assert!(matches!(
            cmd(&["longbridge", "withdrawals", "detail", "88"]),
            Commands::Withdrawals { cmd: Some(WithdrawalsCmd::Detail { id }), .. } if id == "88"
        ));
        // A bare id is a stray word, answered with the detail form.
        assert!(matches!(
            cmd(&["longbridge", "deposits", "123"]),
            Commands::Deposits { cmd: None, stray, .. } if stray == ["123"]
        ));
        let hint = stray_words_error("deposits", &["123".to_string()])
            .expect("an error")
            .to_string();
        assert!(hint.contains("`longbridge deposits detail 123`"), "{hint}");
        let typo = stray_words_error("withdrawals", &["detial".to_string(), "88".to_string()])
            .expect("an error")
            .to_string();
        assert!(
            typo.contains("did you mean `detail`") && typo.contains("withdrawals detail 88"),
            "{typo}"
        );
        assert!(stray_words_error("deposits", &[]).is_none());
    }

    /// Words after a stray id are still parsed: global flags keep working and
    /// `--help` still shows help, so the error is JSON when asked for.
    #[test]
    fn global_flags_after_a_stray_word_still_apply() {
        let cli = parse(&["longbridge", "deposits", "123", "--format", "json"]).expect("parses");
        assert!(matches!(cli.format, OutputFormat::Json));
        assert!(matches!(
            cli.command,
            Some(Commands::Deposits { cmd: None, stray, .. }) if stray == ["123"]
        ));
        let Err(help) = parse(&["longbridge", "deposits", "123", "--help"]) else {
            panic!("`--help` after a stray word must show help");
        };
        assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
    }

    /// Global flags may sit between the command and `detail`, as with `order`.
    #[test]
    fn global_flags_before_detail_are_accepted() {
        for flag in [&["--format", "json"][..], &["-v"], &["--lang", "en"]] {
            let mut args = vec!["longbridge", "deposits"];
            args.extend_from_slice(flag);
            args.extend(["detail", "5"]);
            let cli = parse(&args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(
                matches!(
                    cli.command,
                    Some(Commands::Deposits {
                        cmd: Some(DepositsCmd::Detail { .. }),
                        ..
                    })
                ),
                "{args:?}"
            );
        }
    }

    /// The 0.35.0 names still parse, and know their new form.
    #[test]
    fn renamed_detail_commands_still_parse() {
        let cli = parse(&["longbridge", "deposit-detail", "5"]).expect("old name parses");
        assert!(matches!(cli.command, Some(Commands::DepositDetail { id }) if id == "5"));
        let cli = parse(&["longbridge", "withdrawal-detail", "88"]).expect("old name parses");
        assert!(matches!(cli.command, Some(Commands::WithdrawalDetail { id }) if id == "88"));
        assert_eq!(
            renamed_command("deposit-detail"),
            Some("longbridge deposits detail <ID>")
        );
        assert_eq!(renamed_command("deposits"), None);
    }

    // ─── DC-region flag hygiene ───────────────────────────────────────────────
    //
    // Region-scoped flags must never be `required`. The account's data-center
    // region is inferred from the credential, never passed by the caller, so a
    // user in the other region must be able to run the command without them. A
    // required region flag would force every caller to supply a value that is
    // meaningless for their region — exactly the confusion this wording fixes.

    #[test]
    fn region_scoped_flags_are_never_required() {
        use clap::CommandFactory;
        // Same deep-recursion caveat as `parse`: build the tree on a roomy stack.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let cmd = Cli::command();
                let order = cmd
                    .get_subcommands()
                    .find(|c| c.get_name() == "order")
                    .expect("order command");
                for id in ["action", "page", "limit"] {
                    let arg = order
                        .get_arguments()
                        .find(|a| a.get_id() == id)
                        .unwrap_or_else(|| panic!("order --{id} not found"));
                    assert!(!arg.is_required_set(), "order --{id} must stay optional");
                }
                let detail = order
                    .get_subcommands()
                    .find(|c| c.get_name() == "detail")
                    .expect("order detail command");
                let attached = detail
                    .get_arguments()
                    .find(|a| a.get_id() == "attached")
                    .expect("order detail --attached not found");
                assert!(
                    !attached.is_required_set(),
                    "order detail --attached must stay optional"
                );

                // Dual-region commands that carry region-scoped flags.
                let checks = [
                    ("financial-report", &["kind", "latest"][..]),
                    ("valuation", &["history", "indicator", "range"][..]),
                ];
                for (name, ids) in checks {
                    let sub = cmd
                        .get_subcommands()
                        .find(|c| c.get_name() == name)
                        .unwrap_or_else(|| panic!("{name} command"));
                    for id in ids {
                        let arg = sub
                            .get_arguments()
                            .find(|a| a.get_id() == *id)
                            .unwrap_or_else(|| panic!("{name} --{id} not found"));
                        assert!(!arg.is_required_set(), "{name} --{id} must stay optional");
                    }
                }
            })
            .expect("spawn command-introspection thread")
            .join()
            .expect("command-introspection thread");
    }

    // ─── Format flag ──────────────────────────────────────────────────────────

    #[test]
    fn test_format_default_is_table() {
        let cli = parse(&["longbridge", "quote", "TSLA.US"]).unwrap();
        assert!(matches!(cli.format, OutputFormat::Pretty));
    }

    #[test]
    fn test_format_json_flag() {
        let cli = parse(&["longbridge", "quote", "TSLA.US", "--format", "json"]).unwrap();
        assert!(matches!(cli.format, OutputFormat::Json));
    }

    // ─── Order safety gate ────────────────────────────────────────────────────
    //
    // Order commands must stay dry-run-by-default. If any of these flip, an AI
    // agent (or a stray script) can move real money without a human ever seeing
    // the order, so treat a failure here as a safety regression, not a chore.

    /// The confirmation code a parsed command carries, if any. `None` is a dry
    /// run — the invariant every test below is protecting.
    fn order_execute_code(cli: &Cli) -> Option<String> {
        match &cli.command {
            Some(Commands::Order { cmd: Some(cmd), .. }) => match cmd {
                OrderCmd::Buy { execute, .. }
                | OrderCmd::Sell { execute, .. }
                | OrderCmd::Cancel { execute, .. }
                | OrderCmd::Replace { execute, .. } => execute.clone(),
                _ => panic!("expected a mutating order subcommand"),
            },
            Some(Commands::Grid { cmd: Some(cmd), .. }) => match cmd {
                GridCmd::Submit { execute, .. }
                | GridCmd::Replace { execute, .. }
                | GridCmd::Cancel { execute, .. }
                | GridCmd::Suspend { execute, .. }
                | GridCmd::Restart { execute, .. } => execute.clone(),
                _ => panic!("expected a mutating grid subcommand"),
            },
            _ => panic!("expected an order or grid subcommand"),
        }
    }

    /// A minimal but valid `grid submit`, so the parse exercises the real flag set.
    const GRID_SUBMIT: &[&str] = &[
        "longbridge",
        "grid",
        "submit",
        "700.HK",
        "--base-price",
        "300",
        "--upper-price",
        "350",
        "--lower-price",
        "250",
        "--trigger-type",
        "spread",
        "--trigger-up",
        "5",
        "--trigger-down",
        "5",
        "--quantity",
        "100",
        "--upper-quantity",
        "200",
        "--lower-quantity",
        "100",
    ];

    const MUTATING_ORDER_CMDS: &[&[&str]] = &[
        &[
            "longbridge",
            "order",
            "buy",
            "TSLA.US",
            "10",
            "--price",
            "250",
        ],
        &[
            "longbridge",
            "order",
            "sell",
            "TSLA.US",
            "10",
            "--price",
            "250",
        ],
        &["longbridge", "order", "cancel", "20240101-1"],
        &[
            "longbridge",
            "order",
            "replace",
            "20240101-1",
            "--qty",
            "20",
        ],
        GRID_SUBMIT,
        &["longbridge", "grid", "cancel", "12345"],
        &["longbridge", "grid", "suspend", "12345"],
        &["longbridge", "grid", "restart", "12345"],
    ];

    #[test]
    fn order_commands_are_dry_run_without_execute() {
        for args in MUTATING_ORDER_CMDS {
            let cli = parse(args).expect("should parse");
            assert!(
                order_execute_code(&cli).is_none(),
                "{args:?} must default to a dry run"
            );
        }
    }

    #[test]
    fn order_commands_go_live_only_with_a_confirmation_code() {
        for args in MUTATING_ORDER_CMDS {
            // A bare --execute must not parse: the code is what proves the
            // preview was produced, so omitting it cannot mean "just do it".
            let mut bare = args.to_vec();
            bare.push("--execute");
            assert!(
                parse(&bare).is_err(),
                "{bare:?} must require a confirmation code"
            );

            let mut coded = args.to_vec();
            coded.extend_from_slice(&["--execute", "473"]);
            let cli = parse(&coded).expect("should parse");
            assert_eq!(
                order_execute_code(&cli).as_deref(),
                Some("473"),
                "{coded:?} must carry the code through"
            );
        }
    }

    #[test]
    fn grid_replace_is_dry_run_without_execute() {
        let mut args = vec!["longbridge", "grid", "replace", "12345"];
        args.extend_from_slice(&GRID_SUBMIT[4..]);
        let cli = parse(&args).expect("should parse");
        assert!(
            order_execute_code(&cli).is_none(),
            "grid replace must default to a dry run"
        );

        args.extend_from_slice(&["--execute", "473"]);
        let cli = parse(&args).expect("should parse");
        assert_eq!(
            order_execute_code(&cli).as_deref(),
            Some("473"),
            "grid replace must honour --execute <CODE>"
        );
    }

    #[test]
    fn grid_no_longer_accepts_the_opt_in_dry_run_flag() {
        // `--dry-run` was opt-in safety; the default is now safe, so the flag
        // must be gone rather than lingering as a confusing no-op.
        let mut args = GRID_SUBMIT.to_vec();
        args.push("--dry-run");
        assert!(parse(&args).is_err(), "grid submit must reject --dry-run");
    }

    #[test]
    fn order_commands_reject_the_old_reflexive_yes_flag() {
        // `-y` was the pre-gate "just do it" flag. Keeping it as an alias would
        // preserve exactly the muscle-memory shortcut the gate exists to stop,
        // so it must fail loudly instead of silently placing an order.
        for args in MUTATING_ORDER_CMDS {
            for flag in ["-y", "--yes"] {
                let mut args = args.to_vec();
                args.push(flag);
                assert!(
                    parse(&args).is_err(),
                    "{args:?} must not accept the legacy {flag} flag"
                );
            }
        }
    }

    // ─── Auth ─────────────────────────────────────────────────────────────────

    #[test]
    fn test_auth_login_subcommand() {
        let cli = parse(&["longbridge", "auth", "login"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Auth {
                cmd: AuthCmd::Login { .. }
            })
        ));
    }

    #[test]
    fn test_auth_logout_subcommand() {
        let cli = parse(&["longbridge", "auth", "logout"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Auth {
                cmd: AuthCmd::Logout
            })
        ));
    }

    #[test]
    fn test_acp_agent_id_is_optional() {
        let cli = parse(&["longbridge", "acp"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Acp {
                agent_id: None,
                cmd: None
            })
        ));
    }

    #[test]
    fn test_acp_accepts_agent_id_override() {
        let cli = parse(&["longbridge", "acp", "--agent-id", "custom-agent"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Acp { agent_id: Some(agent_id), .. }) if agent_id == "custom-agent"
        ));
    }

    #[test]
    fn test_acp_auth_login_alias() {
        // ACP clients append the terminal auth method's args to the launch
        // command, producing `longbridge acp auth login`.
        let cli = parse(&["longbridge", "acp", "auth", "login"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Acp {
                cmd: Some(AcpCmd::Auth {
                    action: AcpAuthAction::Login,
                    client_name: None,
                    verbose: false,
                }),
                ..
            })
        ));
    }

    #[test]
    fn test_acp_auth_logout_alias() {
        let cli = parse(&["longbridge", "acp", "auth", "logout"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Acp {
                cmd: Some(AcpCmd::Auth {
                    action: AcpAuthAction::Logout,
                    ..
                }),
                ..
            })
        ));
    }

    #[test]
    fn test_acp_rejects_unknown_alias() {
        assert!(parse(&["longbridge", "acp", "auth", "status"]).is_err());
        assert!(parse(&["longbridge", "acp", "logout"]).is_err());
    }

    // ─── Quote commands ───────────────────────────────────────────────────────

    #[test]
    fn test_quote_single_symbol() {
        let cli = parse(&["longbridge", "quote", "TSLA.US"]).unwrap();
        if let Some(Commands::Quote { symbols }) = cli.command {
            assert_eq!(symbols, vec!["TSLA.US"]);
        } else {
            panic!("expected Quote command");
        }
    }

    #[test]
    fn test_quote_multiple_symbols() {
        let cli = parse(&["longbridge", "quote", "TSLA.US", "700.HK", "AAPL.US"]).unwrap();
        if let Some(Commands::Quote { symbols }) = cli.command {
            assert_eq!(symbols.len(), 3);
        } else {
            panic!("expected Quote command");
        }
    }

    #[test]
    fn symbols_are_upper_cased_at_parse_time() {
        let cli = parse(&["longbridge", "quote", "tsla.us", ".dji.us"]).unwrap();
        let Some(Commands::Quote { symbols }) = cli.command else {
            panic!("expected Quote command");
        };
        assert_eq!(symbols, ["TSLA.US", ".DJI.US"]);

        let cli = parse(&["longbridge", "depth", "aapl.us"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Depth { symbol }) if symbol == "AAPL.US"));

        // Tickers that are not named `symbol` are symbols all the same.
        let cli = parse(&[
            "longbridge",
            "topic",
            "create",
            "--body",
            "x",
            "--tickers",
            "tsla.us,700.hk",
        ])
        .unwrap();
        let Some(Commands::Topic {
            cmd: Some(TopicCmd::Create { tickers, .. }),
            ..
        }) = cli.command
        else {
            panic!("expected topic create");
        };
        assert_eq!(tickers, ["TSLA.US", "700.HK"]);
    }

    #[test]
    fn test_depth_subcommand() {
        let cli = parse(&["longbridge", "depth", "700.HK"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Depth { symbol }) if symbol == "700.HK"));
    }

    #[test]
    fn test_brokers_subcommand() {
        let cli = parse(&["longbridge", "brokers", "700.HK"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Brokers { symbol }) if symbol == "700.HK"));
    }

    #[test]
    fn test_trades_default_count() {
        let cli = parse(&["longbridge", "trades", "TSLA.US"]).unwrap();
        if let Some(Commands::Trades { symbol, count }) = cli.command {
            assert_eq!(symbol, "TSLA.US");
            assert_eq!(count, 20);
        } else {
            panic!("expected Trades command");
        }
    }

    #[test]
    fn test_trades_custom_count() {
        let cli = parse(&["longbridge", "trades", "TSLA.US", "--count", "50"]).unwrap();
        if let Some(Commands::Trades { count, .. }) = cli.command {
            assert_eq!(count, 50);
        } else {
            panic!("expected Trades command");
        }
    }

    #[test]
    fn test_intraday_subcommand() {
        let cli = parse(&["longbridge", "intraday", "TSLA.US"]).unwrap();
        assert!(
            matches!(cli.command, Some(Commands::Intraday { symbol, .. }) if symbol == "TSLA.US")
        );
    }

    #[test]
    fn test_kline_defaults() {
        let cli = parse(&["longbridge", "kline", "TSLA.US"]).unwrap();
        if let Some(Commands::Kline {
            symbol,
            period,
            count,
            adjust,
            ..
        }) = cli.command
        {
            assert_eq!(symbol, Some("TSLA.US".to_string()));
            assert_eq!(period, "day");
            assert_eq!(count, 100);
            assert_eq!(adjust, "none");
        } else {
            panic!("expected Kline command");
        }
    }

    #[test]
    fn test_kline_custom_period() {
        let cli = parse(&[
            "longbridge",
            "kline",
            "TSLA.US",
            "--period",
            "1h",
            "--count",
            "200",
        ])
        .unwrap();
        if let Some(Commands::Kline { period, count, .. }) = cli.command {
            assert_eq!(period, "1h");
            assert_eq!(count, 200);
        } else {
            panic!("expected Kline command");
        }
    }

    #[test]
    fn test_kline_history_with_dates() {
        let cli = parse(&[
            "longbridge",
            "kline",
            "history",
            "TSLA.US",
            "--start",
            "2024-01-01",
            "--end",
            "2024-12-31",
        ])
        .unwrap();
        if let Some(Commands::Kline {
            cmd: Some(KlineCmd::History {
                symbol, start, end, ..
            }),
            ..
        }) = cli.command
        {
            assert_eq!(symbol, "TSLA.US");
            assert_eq!(start, Some("2024-01-01".to_string()));
            assert_eq!(end, Some("2024-12-31".to_string()));
        } else {
            panic!("expected Kline History command");
        }
    }

    #[test]
    fn test_kline_history_offset() {
        let cli = parse(&[
            "longbridge",
            "kline",
            "history",
            "700.HK",
            "--period",
            "1m",
            "--time",
            "2024-06-03 10:00",
            "--direction",
            "forward",
            "--count",
            "30",
        ])
        .unwrap();
        if let Some(Commands::Kline {
            cmd:
                Some(KlineCmd::History {
                    time,
                    direction,
                    count,
                    start,
                    ..
                }),
            ..
        }) = cli.command
        {
            assert_eq!(time, Some("2024-06-03 10:00".to_string()));
            assert_eq!(direction, "forward");
            assert_eq!(count, 30);
            assert_eq!(start, None);
        } else {
            panic!("expected Kline History command");
        }
    }

    #[test]
    fn test_kline_history_offset_defaults() {
        let cli = parse(&["longbridge", "kline", "history", "700.HK"]).unwrap();
        if let Some(Commands::Kline {
            cmd:
                Some(KlineCmd::History {
                    time,
                    direction,
                    count,
                    ..
                }),
            ..
        }) = cli.command
        {
            assert_eq!(time, None);
            assert_eq!(direction, "backward");
            assert_eq!(count, 100);
        } else {
            panic!("expected Kline History command");
        }
    }

    #[test]
    fn test_kline_history_offset_conflicts_with_date_range() {
        for extra in [
            &["--time", "2024-06-03 10:00"][..],
            &["--count", "10"][..],
            &["--direction", "forward"][..],
        ] {
            let mut args = vec![
                "longbridge",
                "kline",
                "history",
                "700.HK",
                "--start",
                "2024-06-01",
                "--end",
                "2024-06-03",
            ];
            args.extend_from_slice(extra);
            assert!(parse(&args).is_err(), "{extra:?} should conflict");
        }
        assert!(parse(&[
            "longbridge",
            "kline",
            "history",
            "700.HK",
            "--direction",
            "up",
        ])
        .is_err());
    }

    #[test]
    fn test_static_subcommand() {
        let cli = parse(&["longbridge", "static", "TSLA.US", "700.HK"]).unwrap();
        if let Some(Commands::Static { symbols }) = cli.command {
            assert_eq!(symbols.len(), 2);
        } else {
            panic!("expected Static command");
        }
    }

    #[test]
    fn test_calc_index_default_fields() {
        let cli = parse(&["longbridge", "calc-index", "TSLA.US"]).unwrap();
        if let Some(Commands::CalcIndex { symbols, fields }) = cli.command {
            assert_eq!(symbols, vec!["TSLA.US"]);
            assert!(fields.contains(&"pe".to_string()));
        } else {
            panic!("expected CalcIndex command");
        }
    }

    #[test]
    fn test_calc_index_custom_fields() {
        let cli = parse(&[
            "longbridge",
            "calc-index",
            "TSLA.US",
            "--fields",
            "pe,pb,eps",
        ])
        .unwrap();
        if let Some(Commands::CalcIndex { fields, .. }) = cli.command {
            assert_eq!(fields, vec!["pe", "pb", "eps"]);
        } else {
            panic!("expected CalcIndex command");
        }
    }

    #[test]
    fn test_capital_default_dist() {
        let cli = parse(&["longbridge", "capital", "TSLA.US"]).unwrap();
        assert!(
            matches!(cli.command, Some(Commands::Capital { ref symbol, flow }) if symbol == "TSLA.US" && !flow)
        );
    }

    #[test]
    fn test_capital_flow_flag() {
        let cli = parse(&["longbridge", "capital", "TSLA.US", "--flow"]).unwrap();
        assert!(
            matches!(cli.command, Some(Commands::Capital { ref symbol, flow }) if symbol == "TSLA.US" && flow)
        );
    }

    #[test]
    fn test_market_temp_default() {
        let cli = parse(&["longbridge", "market-temp"]).unwrap();
        if let Some(Commands::MarketTemp {
            market, history, ..
        }) = cli.command
        {
            assert_eq!(market, "HK");
            assert!(!history);
        } else {
            panic!("expected MarketTemp command");
        }
    }

    #[test]
    fn test_market_temp_history_flag() {
        let cli = parse(&[
            "longbridge",
            "market-temp",
            "US",
            "--history",
            "--start",
            "2024-01-01",
        ])
        .unwrap();
        if let Some(Commands::MarketTemp {
            market,
            history,
            start,
            ..
        }) = cli.command
        {
            assert_eq!(market, "US");
            assert!(history);
            assert_eq!(start, Some("2024-01-01".to_string()));
        } else {
            panic!("expected MarketTemp command");
        }
    }

    #[test]
    fn test_trading_session_subcommand() {
        let cli = parse(&["longbridge", "trading", "session"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Trading {
                cmd: TradingCmd::Session
            })
        ));
    }

    #[test]
    fn test_trading_days_default_market() {
        let cli = parse(&["longbridge", "trading", "days"]).unwrap();
        if let Some(Commands::Trading {
            cmd: TradingCmd::Days { market, .. },
        }) = cli.command
        {
            assert_eq!(market, "HK");
        } else {
            panic!("expected Trading Days command");
        }
    }

    #[test]
    fn test_security_list_subcommand() {
        let cli = parse(&["longbridge", "security-list", "US"]).unwrap();
        if let Some(Commands::SecurityList { market, .. }) = cli.command {
            assert_eq!(market, "US");
        } else {
            panic!("expected SecurityList command");
        }
        let cli = parse(&["longbridge", "security-list", "HK"]).unwrap();
        if let Some(Commands::SecurityList { market, .. }) = cli.command {
            assert_eq!(market, "HK");
        } else {
            panic!("expected SecurityList command");
        }
    }

    #[test]
    fn test_participants_subcommand() {
        let cli = parse(&["longbridge", "participants"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Participants)));
    }

    #[test]
    fn test_subscriptions_subcommand() {
        let cli = parse(&["longbridge", "subscriptions"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Subscriptions)));
    }

    // ─── Options & Warrants ───────────────────────────────────────────────────

    #[test]
    fn test_option_quote_subcommand() {
        let cli = parse(&["longbridge", "option", "quote", "AAPL240119C190000"]).unwrap();
        if let Some(Commands::Option {
            cmd: OptionCmd::Quote { symbols },
        }) = cli.command
        {
            assert_eq!(symbols, vec!["AAPL240119C190000"]);
        } else {
            panic!("expected Option Quote command");
        }
    }

    #[test]
    fn test_option_chain_no_date() {
        let cli = parse(&["longbridge", "option", "chain", "AAPL.US"]).unwrap();
        if let Some(Commands::Option {
            cmd: OptionCmd::Chain { symbol, date },
        }) = cli.command
        {
            assert_eq!(symbol, "AAPL.US");
            assert!(date.is_none());
        } else {
            panic!("expected Option Chain command");
        }
    }

    #[test]
    fn test_option_chain_with_date() {
        let cli = parse(&[
            "longbridge",
            "option",
            "chain",
            "AAPL.US",
            "--date",
            "2024-01-19",
        ])
        .unwrap();
        if let Some(Commands::Option {
            cmd: OptionCmd::Chain { date, .. },
        }) = cli.command
        {
            assert_eq!(date, Some("2024-01-19".to_string()));
        } else {
            panic!("expected Option Chain command");
        }
    }

    #[test]
    fn test_warrant_quote_subcommand() {
        let cli = parse(&["longbridge", "warrant", "quote", "12345.HK"]).unwrap();
        if let Some(Commands::Warrant {
            cmd: Some(WarrantCmd::Quote { symbols }),
            ..
        }) = cli.command
        {
            assert_eq!(symbols, vec!["12345.HK"]);
        } else {
            panic!("expected Warrant Quote command");
        }
    }

    #[test]
    fn test_warrant_list_positional() {
        let cli = parse(&["longbridge", "warrant", "700.HK"]).unwrap();
        if let Some(Commands::Warrant { symbol, cmd: None }) = cli.command {
            assert_eq!(symbol, Some("700.HK".to_string()));
        } else {
            panic!("expected Warrant positional command");
        }
    }

    #[test]
    fn test_warrant_issuers_subcommand() {
        let cli = parse(&["longbridge", "warrant", "issuers"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Warrant {
                cmd: Some(WarrantCmd::Issuers),
                ..
            })
        ));
    }

    // ─── Watchlist ────────────────────────────────────────────────────────────

    #[test]
    fn test_watchlist_no_subcommand() {
        let cli = parse(&["longbridge", "watchlist"]).unwrap();
        if let Some(Commands::Watchlist { cmd }) = cli.command {
            assert!(cmd.is_none());
        } else {
            panic!("expected Watchlist command");
        }
    }

    #[test]
    fn test_watchlist_create() {
        let cli = parse(&["longbridge", "watchlist", "create", "Tech Stocks"]).unwrap();
        if let Some(Commands::Watchlist {
            cmd: Some(WatchlistCmd::Create { name }),
        }) = cli.command
        {
            assert_eq!(name, "Tech Stocks");
        } else {
            panic!("expected Watchlist Create command");
        }
    }

    #[test]
    fn test_watchlist_delete() {
        let cli = parse(&["longbridge", "watchlist", "delete", "123"]).unwrap();
        if let Some(Commands::Watchlist {
            cmd: Some(WatchlistCmd::Delete { id, purge, .. }),
        }) = cli.command
        {
            assert_eq!(id, 123);
            assert!(!purge);
        } else {
            panic!("expected Watchlist Delete command");
        }
    }

    #[test]
    fn test_watchlist_delete_purge() {
        let cli = parse(&["longbridge", "watchlist", "delete", "123", "--purge"]).unwrap();
        if let Some(Commands::Watchlist {
            cmd: Some(WatchlistCmd::Delete { purge, .. }),
        }) = cli.command
        {
            assert!(purge);
        } else {
            panic!("expected Watchlist Delete command");
        }
    }

    #[test]
    fn test_watchlist_update_add() {
        let cli = parse(&[
            "longbridge",
            "watchlist",
            "update",
            "123",
            "--add",
            "TSLA.US",
            "--add",
            "AAPL.US",
        ])
        .unwrap();
        if let Some(Commands::Watchlist {
            cmd: Some(WatchlistCmd::Update { id, add, .. }),
        }) = cli.command
        {
            assert_eq!(id, 123);
            assert_eq!(add, vec!["TSLA.US", "AAPL.US"]);
        } else {
            panic!("expected Watchlist Update command");
        }
    }

    #[test]
    fn test_watchlist_update_remove() {
        let cli = parse(&[
            "longbridge",
            "watchlist",
            "update",
            "456",
            "--remove",
            "700.HK",
        ])
        .unwrap();
        if let Some(Commands::Watchlist {
            cmd: Some(WatchlistCmd::Update { id, remove, .. }),
        }) = cli.command
        {
            assert_eq!(id, 456);
            assert_eq!(remove, vec!["700.HK"]);
        } else {
            panic!("expected Watchlist Update command");
        }
    }

    // ─── Trade commands ───────────────────────────────────────────────────────

    #[test]
    fn test_order_list_defaults() {
        let cli = parse(&["longbridge", "order"]).unwrap();
        if let Some(Commands::Order {
            history,
            start,
            end,
            symbol,
            cmd: None,
            ..
        }) = cli.command
        {
            assert!(!history);
            assert!(start.is_none());
            assert!(end.is_none());
            assert!(symbol.is_none());
        } else {
            panic!("expected Order list command");
        }
    }

    #[test]
    fn test_order_list_history_with_filters() {
        let cli = parse(&[
            "longbridge",
            "order",
            "--history",
            "--start",
            "2024-01-01",
            "--symbol",
            "TSLA.US",
        ])
        .unwrap();
        if let Some(Commands::Order {
            history,
            start,
            symbol,
            cmd: None,
            ..
        }) = cli.command
        {
            assert!(history);
            assert_eq!(start, Some("2024-01-01".to_string()));
            assert_eq!(symbol, Some("TSLA.US".to_string()));
        } else {
            panic!("expected Order list command");
        }
    }

    #[test]
    fn test_order_detail_subcommand() {
        let cli = parse(&["longbridge", "order", "detail", "order-123"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Order {
                cmd: Some(OrderCmd::Detail { order_id, .. }),
                ..
            }) if order_id == "order-123"
        ));
    }

    #[test]
    fn test_order_executions_subcommand() {
        let cli = parse(&["longbridge", "order", "executions"]).unwrap();
        if let Some(Commands::Order {
            cmd: Some(OrderCmd::Executions { history, .. }),
            ..
        }) = cli.command
        {
            assert!(!history);
        } else {
            panic!("expected Order Executions command");
        }
    }

    #[test]
    fn test_order_buy_subcommand() {
        let cli = parse(&[
            "longbridge",
            "order",
            "buy",
            "TSLA.US",
            "100",
            "--price",
            "250.00",
        ])
        .unwrap();
        if let Some(Commands::Order {
            cmd:
                Some(OrderCmd::Buy {
                    symbol,
                    quantity,
                    price,
                    order_type,
                    tif,
                    ..
                }),
            ..
        }) = cli.command
        {
            assert_eq!(symbol, "TSLA.US");
            assert_eq!(quantity, 100);
            assert_eq!(price, Some("250.00".to_string()));
            assert_eq!(order_type, "LO");
            assert_eq!(tif, "day");
        } else {
            panic!("expected Order Buy command");
        }
    }

    #[test]
    fn test_order_sell_subcommand() {
        let cli = parse(&[
            "longbridge",
            "order",
            "sell",
            "TSLA.US",
            "50",
            "--price",
            "260.00",
        ])
        .unwrap();
        if let Some(Commands::Order {
            cmd:
                Some(OrderCmd::Sell {
                    symbol,
                    quantity,
                    price,
                    ..
                }),
            ..
        }) = cli.command
        {
            assert_eq!(symbol, "TSLA.US");
            assert_eq!(quantity, 50);
            assert_eq!(price, Some("260.00".to_string()));
        } else {
            panic!("expected Order Sell command");
        }
    }

    #[test]
    fn test_order_cancel_subcommand() {
        let cli = parse(&["longbridge", "order", "cancel", "order-456"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Order {
                cmd: Some(OrderCmd::Cancel { order_id, .. }),
                ..
            }) if order_id == "order-456"
        ));
    }

    #[test]
    fn test_order_delayed_until_flags() {
        let cli = parse(&[
            "longbridge",
            "order",
            "buy",
            "700.HK",
            "100",
            "--price",
            "400",
            "--delayed-until",
            "2026-12-16T09:30:00+08:00",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Order {
                cmd: Some(OrderCmd::Buy { delayed_until: Some(ref d), .. }),
                ..
            }) if d == "2026-12-16T09:30:00+08:00"
        ));
        let cli = parse(&[
            "longbridge",
            "order",
            "replace",
            "order-789",
            "--qty",
            "100",
            "--delayed-until",
            "clear",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Order {
                cmd: Some(OrderCmd::Replace { delayed_until: Some(ref d), .. }),
                ..
            }) if d == "clear"
        ));
    }

    #[test]
    fn test_order_replace_subcommand() {
        let cli = parse(&[
            "longbridge",
            "order",
            "replace",
            "order-789",
            "--qty",
            "200",
            "--price",
            "255.00",
        ])
        .unwrap();
        if let Some(Commands::Order {
            cmd:
                Some(OrderCmd::Replace {
                    order_id,
                    qty,
                    price,
                    ..
                }),
            ..
        }) = cli.command
        {
            assert_eq!(order_id, "order-789");
            assert_eq!(qty, Some(200));
            assert_eq!(price, Some("255.00".to_string()));
        } else {
            panic!("expected Order Replace command");
        }
    }

    #[test]
    fn test_assets_no_currency() {
        let cli = parse(&["longbridge", "assets"]).unwrap();
        if let Some(Commands::Assets { currency }) = cli.command {
            assert_eq!(currency, Some("USD".to_string()));
        } else {
            panic!("expected Assets command");
        }
    }

    #[test]
    fn test_assets_with_currency() {
        let cli = parse(&["longbridge", "assets", "--currency", "HKD"]).unwrap();
        if let Some(Commands::Assets { currency }) = cli.command {
            assert_eq!(currency, Some("HKD".to_string()));
        } else {
            panic!("expected Assets command");
        }
    }

    #[test]
    fn test_cash_flow_subcommand() {
        let cli = parse(&[
            "longbridge",
            "cash-flow",
            "--start",
            "2024-01-01",
            "--end",
            "2024-03-31",
        ])
        .unwrap();
        if let Some(Commands::CashFlow { start, end }) = cli.command {
            assert_eq!(start, Some("2024-01-01".to_string()));
            assert_eq!(end, Some("2024-03-31".to_string()));
        } else {
            panic!("expected CashFlow command");
        }
    }

    #[test]
    fn test_positions_subcommand() {
        let cli = parse(&["longbridge", "positions"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Positions)));
    }

    #[test]
    fn test_fund_positions_subcommand() {
        let cli = parse(&["longbridge", "fund-positions"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::FundPositions)));
    }

    #[test]
    fn test_margin_ratio_subcommand() {
        let cli = parse(&["longbridge", "margin-ratio", "TSLA.US"]).unwrap();
        assert!(
            matches!(cli.command, Some(Commands::MarginRatio { symbol }) if symbol == "TSLA.US")
        );
    }

    #[test]
    fn test_risk_assessment_subcommand() {
        let cli = parse(&["longbridge", "risk-assessment"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::RiskAssessment)));
        // Takes no arguments.
        assert!(parse(&["longbridge", "risk-assessment", "TSLA.US"]).is_err());
    }

    #[test]
    fn test_max_qty_subcommand() {
        let cli = parse(&[
            "longbridge",
            "max-qty",
            "TSLA.US",
            "--side",
            "buy",
            "--price",
            "250",
        ])
        .unwrap();
        if let Some(Commands::MaxQty {
            symbol,
            side,
            price,
            order_type,
        }) = cli.command
        {
            assert_eq!(symbol, "TSLA.US");
            assert_eq!(side, "buy");
            assert_eq!(price, Some("250".to_string()));
            assert_eq!(order_type, "LO");
        } else {
            panic!("expected MaxQty command");
        }
    }

    // ─── Agent ────────────────────────────────────────────────────────────────

    #[test]
    fn test_agent_workspaces() {
        let cli = parse(&["longbridge", "agent", "workspaces"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Agent {
                cmd: Some(AgentCmd::Workspaces),
                ..
            })
        ));
    }

    /// `workspace` was a top-level command before it moved under `agent`;
    /// the singular alias keeps that spelling working.
    #[test]
    fn test_agent_workspace_singular_alias() {
        let cli = parse(&["longbridge", "agent", "workspace"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Agent {
                cmd: Some(AgentCmd::Workspaces),
                ..
            })
        ));
    }

    #[test]
    fn test_agent_list_flags() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "list",
            "--workspace",
            "33",
            "--name",
            "选股",
            "--published",
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd:
                Some(AgentCmd::List {
                    workspace,
                    name,
                    published,
                    ..
                }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent List");
        };
        assert_eq!(workspace.as_deref(), Some("33"));
        assert_eq!(name.as_deref(), Some("选股"));
        assert!(published);
    }

    #[test]
    fn test_agent_list_public_flag() {
        let cli = parse(&["longbridge", "agent", "list", "--public"]).unwrap();
        let Some(Commands::Agent {
            cmd: Some(AgentCmd::List { public, .. }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent List");
        };
        assert!(public);

        // The catalog belongs to no workspace, so combining the two scopes
        // is a contradiction clap rejects up front.
        assert!(
            parse(&[
                "longbridge",
                "agent",
                "list",
                "--public",
                "--workspace",
                "33"
            ])
            .is_err(),
            "--public and --workspace must conflict"
        );
    }

    #[test]
    fn test_agent_chat_first_round() {
        let cli = parse(&["longbridge", "agent", "chat", "chatbot", "analyze TSLA"]).unwrap();
        let Some(Commands::Agent {
            cmd: Some(AgentCmd::Chat {
                agent_uid, args, ..
            }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Chat");
        };
        assert_eq!(agent_uid, "chatbot");
        assert_eq!(args, vec!["analyze TSLA"]);
    }

    #[test]
    fn test_agent_chat_positional_followup() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "chat",
            "chatbot",
            "ct_1",
            "13025051",
            "and NVDA?",
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd: Some(AgentCmd::Chat { args, .. }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Chat");
        };
        assert_eq!(args.len(), 3);
    }

    #[test]
    fn test_agent_chat_flag_followup_with_equals() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "chat",
            "chatbot",
            "and NVDA?",
            "--chat-uid=ct_1",
            "--parent-message-id=13025051",
            "--stream",
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd:
                Some(AgentCmd::Chat {
                    chat_uid,
                    parent_message_id,
                    stream,
                    ..
                }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Chat");
        };
        assert_eq!(chat_uid.as_deref(), Some("ct_1"));
        assert_eq!(parent_message_id.as_deref(), Some("13025051"));
        assert!(stream);
    }

    #[test]
    fn test_agent_continue_positional_and_answers() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "continue",
            "chatbot",
            "ct_1",
            "13025051",
            "--answer",
            "call_a:Which period?=1m",
            "--answer",
            "call_a:Which market?=US",
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd:
                Some(AgentCmd::Continue {
                    agent_uid,
                    ids,
                    answer,
                    ..
                }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Continue");
        };
        assert_eq!(agent_uid, "chatbot");
        assert_eq!(ids, vec!["ct_1", "13025051"]);
        assert_eq!(answer.len(), 2);
    }

    #[test]
    fn test_agent_continue_flag_form() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "continue",
            "chatbot",
            "--chat-uid=ct_1",
            "--message-id=13025051",
            "--interactive",
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd:
                Some(AgentCmd::Continue {
                    ids,
                    chat_uid,
                    message_id,
                    interactive,
                    ..
                }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Continue");
        };
        assert!(ids.is_empty());
        assert_eq!(chat_uid.as_deref(), Some("ct_1"));
        assert_eq!(message_id.as_deref(), Some("13025051"));
        assert!(interactive);
    }

    #[test]
    fn test_agent_continue_answers_json() {
        let cli = parse(&[
            "longbridge",
            "agent",
            "continue",
            "chatbot",
            "ct_1",
            "13025051",
            "--answers-json",
            r#"{"call_a":{"Is P/E=20 acceptable?":"yes"}}"#,
        ])
        .unwrap();
        let Some(Commands::Agent {
            cmd:
                Some(AgentCmd::Continue {
                    answer,
                    answers_json,
                    ..
                }),
            ..
        }) = cli.command
        else {
            panic!("expected Agent Continue");
        };
        assert!(answer.is_empty());
        assert_eq!(
            answers_json.as_deref(),
            Some(r#"{"call_a":{"Is P/E=20 acceptable?":"yes"}}"#)
        );
    }

    #[test]
    fn test_agent_continue_answers_json_conflicts_with_answer() {
        assert!(parse(&[
            "longbridge",
            "agent",
            "continue",
            "chatbot",
            "ct_1",
            "13025051",
            "--answer",
            "1m",
            "--answers-json",
            r#"{"call_a":{"q":"a"}}"#,
        ])
        .is_err());
    }

    #[test]
    fn test_agent_skill_flag() {
        let cli = parse(&["longbridge", "agent", "--skill"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Agent {
                cmd: None,
                skill: true
            })
        ));
    }

    #[test]
    fn test_agent_skills_alias() {
        // `--skills` is the undocumented compatibility alias: the plural form
        // shipped first, so harnesses pinned to it must keep working.
        let cli = parse(&["longbridge", "agent", "--skills"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Agent {
                cmd: None,
                skill: true
            })
        ));
    }

    #[test]
    fn agent_skill_is_advertised_but_skills_alias_is_hidden() {
        let help = render_subcommand_help("agent").expect("agent is a subcommand");
        assert!(help.contains("--skill"), "help must advertise --skill");
        assert!(
            !help.contains("--skills"),
            "the plural alias must stay out of --help: {help}"
        );
    }

    #[test]
    fn bare_group_help_lists_every_subcommand() {
        // Bare `agent` prints this instead of running a command, so the text
        // must actually name what the user can run next.
        let agent = render_subcommand_help("agent").expect("agent is a subcommand");
        for sub in ["list", "chat", "continue", "workspaces"] {
            assert!(agent.contains(sub), "agent help must mention `{sub}`");
        }
    }

    #[test]
    fn render_subcommand_help_rejects_unknown_group() {
        assert!(render_subcommand_help("definitely-not-a-command").is_none());
    }

    // ─── Error cases ──────────────────────────────────────────────────────────

    #[test]
    fn test_unknown_subcommand_fails() {
        assert!(parse(&["longbridge", "nonexistent"]).is_err());
    }

    #[test]
    fn test_no_subcommand_is_valid() {
        let cli = parse(&["longbridge"]).unwrap();
        assert!(cli.command.is_none());
    }
}
