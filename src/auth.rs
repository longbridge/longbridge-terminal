//! Auth utilities for Longbridge `OpenAPI`.

use anyhow::{Context, Result};
use futures::StreamExt as _;
use longbridge::oauth::TokenStorage as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub const CALLBACK_PORT: u16 = 60355;

/// Return the effective client ID used to build the runtime OAuth context and
/// refresh tokens.
///
/// Every login flow persists the `client_id` it authenticated with into the
/// local registration file: the browser / device flows store the id they
/// dynamically registered (RFC 7591), and the paste-code (`--auth-code <CODE>`)
/// flow stores the id carried inside the authorization code (the Connect AI
/// page registers it per Agent Name). Returns an empty string only when no
/// login has happened yet, in which case callers surface a re-auth prompt.
pub fn effective_client_id() -> String {
    load_registration().map(|r| r.client_id).unwrap_or_default()
}

/// OAuth client registration persisted locally so refresh can reuse the same
/// `client_id` the session authenticated with.
///
/// The browser / device flows register the client themselves (RFC 7591) and
/// fill in `registration_access_token` / `registration_client_uri`, which allow
/// the registration to be revoked on logout (RFC 7592). The paste-code flow
/// records only the `client_id` carried in the authorization code — the client
/// was registered server-side by the Connect AI page, so the CLI has no
/// management credentials and those fields stay `None`.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
struct ClientRegistration {
    client_id: String,
    #[serde(default)]
    registration_access_token: Option<String>,
    #[serde(default)]
    registration_client_uri: Option<String>,
}

fn registration_file_path() -> Result<PathBuf> {
    // Keep staging and production registrations separate: a `client_id`
    // registered against one environment is not valid on the other, so they
    // must not share a file.
    let filename = if crate::region::is_test_env() {
        "cli-registration-staging"
    } else {
        "cli-registration"
    };
    Ok(dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("Failed to get home directory"))?
        .join(".longbridge")
        .join("openapi")
        .join(filename))
}

fn load_registration() -> Option<ClientRegistration> {
    let path = registration_file_path().ok()?;
    let content = fs::read_to_string(path).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_registration(reg: &ClientRegistration) -> Result<()> {
    let path = registration_file_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("Failed to create config directory")?;
    }
    let json = serde_json::to_string_pretty(reg).context("Failed to serialize registration")?;
    fs::write(&path, json).context("Failed to write registration file")?;
    crate::secure_storage::harden_file_permissions(&path);
    Ok(())
}

/// Suffix appended to every registered client name so the entry is identifiable
/// as a Longbridge CLI login in the user's authorized-apps list.
const CLIENT_NAME_SUFFIX: &str = " (Longbridge CLI)";

/// Normalize a user-supplied client name (from `--client-name`) by appending the
/// [`CLIENT_NAME_SUFFIX`], e.g. `Claude Code` becomes `Claude Code (Longbridge CLI)`.
/// The suffix is not duplicated if the input already ends with it.
fn apply_client_name_suffix(name: String) -> String {
    let name = name.trim();
    if name.ends_with(CLIENT_NAME_SUFFIX) {
        name.to_owned()
    } else {
        format!("{name}{CLIENT_NAME_SUFFIX}")
    }
}

/// Build the OAuth client name used for dynamic registration, identifying the device
/// in the user's authorized-apps list.
///
/// Format is `<user>@<machine> (Longbridge CLI)`, e.g. `jason@huacnlee-macbook
/// (Longbridge CLI)`. The login user name comes first, followed by the host name (which
/// usually encodes the device type). When the host name is unavailable it falls back to
/// the OS label so a generic server login still gets a device hint, e.g. `ubuntu@Linux
/// (Longbridge CLI)`. When the user name is unavailable the machine part is used alone.
fn client_name() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        "ios" => "iOS",
        "android" => "Android",
        "freebsd" => "FreeBSD",
        other => other,
    };

    let machine = hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .and_then(|h| h.split('.').next().map(str::to_owned))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| os.to_owned());

    match whoami::fallible::username().ok().filter(|s| !s.is_empty()) {
        Some(user) => format!("{user}@{machine}{CLIENT_NAME_SUFFIX}"),
        None => format!("{machine}{CLIENT_NAME_SUFFIX}"),
    }
}

/// Build a reqwest HTTP client with the Longbridge terminal User-Agent.
fn build_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("longbridge-terminal/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Failed to build HTTP client")
}

/// Register a new OAuth client via RFC 7591 dynamic client registration.
///
/// `name_override` lets the caller declare an explicit client name (e.g. via
/// `--client-name`); when `None` the auto-derived [`client_name`] is used.
async fn register_new_client(
    http_client: &reqwest::Client,
    verbose: bool,
    name_override: Option<String>,
) -> Result<ClientRegistration> {
    let url = format!("{}/register", oauth_base_url());
    if verbose {
        eprintln!("POST {url}  (dynamic client registration)");
    }

    let body = serde_json::json!({
        "client_name": name_override.map_or_else(client_name, apply_client_name_suffix),
        "redirect_uris": [format!("http://localhost:{CALLBACK_PORT}/callback")],
    });

    let resp = http_client
        .post(&url)
        .json(&body)
        .send()
        .await
        .context("Client registration request failed")?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Client registration failed ({status}): {text}");
    }

    let data: serde_json::Value = resp
        .json()
        .await
        .context("Failed to parse registration response")?;

    Ok(ClientRegistration {
        client_id: data["client_id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("No client_id in registration response"))?
            .to_owned(),
        registration_access_token: Some(
            data["registration_access_token"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("No registration_access_token in response"))?
                .to_owned(),
        ),
        registration_client_uri: Some(
            data["registration_client_uri"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("No registration_client_uri in response"))?
                .to_owned(),
        ),
    })
}

/// Return the locally persisted client registration if present, otherwise register a
/// new one (RFC 7591). Reusing the stored registration across logins avoids creating a
/// duplicate `client_id` on the server every time the CLI authenticates.
///
/// An explicit `name_override` (from `--client-name`) forces a fresh registration so the
/// new name takes effect: any prior registration is revoked (RFC 7592) and replaced,
/// rather than silently reused.
async fn get_or_register_client(
    http_client: &reqwest::Client,
    verbose: bool,
    name_override: Option<String>,
) -> Result<ClientRegistration> {
    if name_override.is_some() {
        // Explicit name requested: drop the old client so the new name replaces it
        // instead of being ignored in favor of the cached registration.
        revoke_client_registration(http_client).await;
    } else if let Some(reg) = load_registration() {
        if verbose {
            eprintln!("Reusing existing client registration ({})", reg.client_id);
        }
        return Ok(reg);
    }
    // Persist immediately, before the (interactive, possibly-abandoned) login
    // proceeds. If we waited until login succeeded, an aborted login — timeout,
    // Ctrl+C, or an unauthorized browser — would leave a server-side client_id
    // with no local record, and the next attempt would register a duplicate.
    // Saving here guarantees one machine keeps exactly one client_id.
    let reg = register_new_client(http_client, verbose, name_override).await?;
    save_registration(&reg)?;
    Ok(reg)
}

/// Revoke the stored client registration via RFC 7592 DELETE, then remove the local file.
/// Silently succeeds if no registration is stored or the server returns an error.
async fn revoke_client_registration(http_client: &reqwest::Client) {
    let Some(reg) = load_registration() else {
        return;
    };

    // Only CLI-registered clients (browser / device flows) carry management
    // credentials; the paste-code flow stores just a client_id with no way to
    // revoke server-side, so skip the DELETE for those and only drop the file.
    if let (Some(uri), Some(token)) = (&reg.registration_client_uri, &reg.registration_access_token)
    {
        if let Ok(resp) = http_client.delete(uri).bearer_auth(token).send().await {
            tracing::debug!("Client registration revocation: HTTP {}", resp.status());
        }
    }

    if let Ok(path) = registration_file_path() {
        let _ = fs::remove_file(path);
    }
}

/// Return the OAuth base URL for the current environment and region.
fn oauth_base_url() -> String {
    format!("{}/oauth2", crate::region::http_url())
}

/// Return the OAuth base URL for an explicit data-center region (`"us"` / `"ap"`).
///
/// The US data center is only reachable through the global (`.com`) access
/// point: `.cn` has no route to it and rejects US requests outright (an
/// authorization code comes back as `invalid_grant: code not found`) no matter
/// what `x-dc-region` says — the header selects the DC, it cannot create a
/// route to one. Region-aware selection still applies to AP, since `.com` may
/// be unreachable from China Mainland networks.
fn oauth_base_url_for_region(dc_region: longbridge::DcRegion) -> String {
    if !crate::region::is_test_env() && dc_region == longbridge::DcRegion::Us {
        return format!("{}/oauth2", crate::region::HTTP_URL_GLOBAL);
    }
    oauth_base_url()
}

/// Return the OAuth base URL to use for a credential carrying a data-center
/// prefix (`us_…` / `ap_…`), such as an authorization code or a refresh token.
fn oauth_base_url_for(credential: &str) -> String {
    oauth_base_url_for_region(longbridge::DcRegion::from_credential(credential))
}

/// `/connect` reverse-authorization page URL for the current region.
fn connect_url() -> String {
    format!("{}/connect", crate::region::open_url())
}

/// Redirect URI bound to the authorization code generated by the Connect AI
/// page. Must exactly match the `redirect_uri` the code was issued against.
fn agent_redirect_uri() -> String {
    format!("{}/connect/done", crate::region::open_url())
}

pub fn token_file_path() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("Failed to get home directory"))?
        .join(".longbridge")
        .join("openapi")
        .join("cli-auth"))
}

/// Invite code file path: `~/.longbridge/openapi/invite-code`
fn invite_code_file_path() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("Failed to get home directory"))?
        .join(".longbridge")
        .join("openapi")
        .join("invite-code"))
}

/// Default `account_channel` used when no token is present or the JWT
/// cannot be decoded. Matches the historical hardcoded value across the CLI/TUI.
pub const DEFAULT_ACCOUNT_CHANNEL: &str = "lb";

/// Decode a JWT payload (no signature verification) as a JSON value.
///
/// Lenient about the encoding: base64url or the standard alphabet, with or
/// without `=` padding. API-key tokens carry a prefix such as `hk_m_` on the
/// header segment; the payload is still the second `.`-separated segment.
fn decode_jwt_payload(token: &str) -> Option<serde_json::Value> {
    use base64::Engine as _;
    let payload = token.split('.').nth(1)?.trim().trim_end_matches('=');
    let url_safe: String = payload
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            c => c,
        })
        .collect();
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(url_safe)
        .ok()?;
    serde_json::from_slice(&decoded).ok()
}

/// The access token stored by `longbridge auth login`, if one can be read.
fn stored_access_token() -> Option<String> {
    let full = crate::secure_storage::EncryptedFileTokenStorage::load_full(&effective_client_id())?;
    full["access_token"].as_str().map(str::to_owned)
}

/// Every account-channel claim an access token makes, in precedence order:
/// the top-level `ac`, `account_channel` inside the `sub` JSON, then a
/// top-level `account_channel`. Trimmed; blank claims are left out, and an
/// undecodable token makes none.
fn account_channel_claims(token: &str) -> Vec<String> {
    let Some(claims) = decode_jwt_payload(token) else {
        return Vec::new();
    };
    let non_empty = |v: &serde_json::Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let sub = claims["sub"]
        .as_str()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
    [
        non_empty(&claims["ac"]),
        sub.as_ref()
            .and_then(|sub| non_empty(&sub["account_channel"])),
        non_empty(&claims["account_channel"]),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The account channel named by an access token: the first of
/// [`account_channel_claims`]. `None` when the token cannot be decoded or
/// names none. This is the value sent as `account_channel` on requests.
pub fn account_channel_from_token(token: &str) -> Option<String> {
    account_channel_claims(token).into_iter().next()
}

/// The app an access token was issued for (e.g. `longbridge` for the
/// Longbridge Hong Kong app, `longbridge_sg` for Singapore): `app_id` inside
/// the `sub` JSON, then a top-level `app_id`. Trimmed; blank values are
/// skipped. `None` when the token cannot be decoded or names none, as for
/// API-key tokens.
pub fn app_id_from_token(token: &str) -> Option<String> {
    let claims = decode_jwt_payload(token)?;
    let non_empty = |v: &serde_json::Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    claims["sub"]
        .as_str()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|sub| non_empty(&sub["app_id"]))
        .or_else(|| non_empty(&claims["app_id"]))
}

/// Whether an access token belongs to a paper-trading account: every channel
/// claim it makes names `papertrading`. Claims that disagree, or no claim at
/// all, count as a real-money account — the label must never call real money
/// simulated.
pub fn is_papertrading_token(token: &str) -> bool {
    let claims = account_channel_claims(token);
    !claims.is_empty()
        && claims
            .iter()
            .all(|c| c.to_ascii_lowercase().contains("papertrading"))
}

/// [`is_papertrading_token`] for the stored access token.
pub fn is_papertrading_account() -> bool {
    stored_access_token().is_some_and(|t| is_papertrading_token(&t))
}

/// Read the logged-in user's `account_channel` from the local access token,
/// as [`account_channel_from_token`].
pub fn account_channel() -> Option<String> {
    account_channel_from_token(&stored_access_token()?)
}

/// Account channels of Longbridge Hong Kong accounts, compared lowercase.
const HONG_KONG_ACCOUNT_CHANNELS: &[&str] = &["lb", "lb_hk"];

/// App ids of the Longbridge Hong Kong app, compared lowercase. A
/// paper-trading token names the shared `lb_papertrading` channel whatever the
/// member's region, so for paper trading the app the token was issued for is
/// what marks a Hong Kong member.
const HONG_KONG_APP_IDS: &[&str] = &["longbridge"];

/// Whether an account channel belongs to a Longbridge Hong Kong account.
///
/// `lb` and `lb_hk`, compared trimmed and case-insensitively. An unknown
/// channel (`None`) counts as Hong Kong: the restriction fails closed.
pub fn is_hong_kong_channel(channel: Option<&str>) -> bool {
    channel.is_none_or(|c| {
        let c = c.trim().to_ascii_lowercase();
        c.is_empty() || HONG_KONG_ACCOUNT_CHANNELS.contains(&c.as_str())
    })
}

/// Whether an access token belongs to a Longbridge Hong Kong account: its
/// channel ([`account_channel_from_token`]) is a Hong Kong one
/// ([`is_hong_kong_channel`]), or it is a paper-trading channel (contains
/// `papertrading`) on a token issued for the Hong Kong app
/// ([`app_id_from_token`] is `longbridge`). Both compared trimmed and
/// case-insensitively. A missing or undecodable token counts as Hong Kong, as
/// [`is_hong_kong_channel`]; paper trading with no app id, or on another app
/// such as `longbridge_sg`, does not.
pub fn is_hong_kong_token(token: Option<&str>) -> bool {
    let channel = token.and_then(account_channel_from_token);
    if is_hong_kong_channel(channel.as_deref()) {
        return true;
    }
    let papertrading = channel
        .as_deref()
        .is_some_and(|c| c.trim().to_ascii_lowercase().contains("papertrading"));
    let hong_kong_app = token
        .and_then(app_id_from_token)
        .is_some_and(|app| HONG_KONG_APP_IDS.contains(&app.trim().to_ascii_lowercase().as_str()));
    papertrading && hong_kong_app
}

/// Whether the logged-in user is a Longbridge Hong Kong account, decided from
/// the stored access token without any request.
pub fn is_hong_kong_account() -> bool {
    is_hong_kong_token(stored_access_token().as_deref())
}

/// Whether an access token is stored and readable, so a decision made from it
/// reflects the account rather than a logged-out state.
pub fn has_stored_access_token() -> bool {
    stored_access_token().is_some()
}

/// Read the logged-in user's member id from the local access token.
///
/// Decoded from the token rather than fetched, so callers pay no network round
/// trip and need no initialised `OpenAPI` context — which is what makes it usable
/// from a one-shot command.
///
/// The claim's spelling is not guaranteed across token versions, so several are
/// tried. `None` means signed out, or a token that carries no member id; both
/// are ordinary, and callers are expected to carry on without one.
pub fn member_id() -> Option<String> {
    let full = crate::secure_storage::EncryptedFileTokenStorage::load_full(&effective_client_id())?;
    let claims = decode_jwt_payload(full["access_token"].as_str()?)?;
    member_id_from_claims(&claims)
}

/// The member id to send as a request parameter, from the local access token.
///
/// Stricter than [`member_id`], which is an analytics identity and accepts any
/// user-ish claim: this takes only a real member-id claim — the top-level `mid`,
/// or `member_id`/`memberId` inside `sub` — and only a positive integer. A token
/// without one yields `None`, so the caller asks the server instead of sending
/// an account or user id where a member id belongs.
pub fn request_member_id() -> Option<i64> {
    let full = crate::secure_storage::EncryptedFileTokenStorage::load_full(&effective_client_id())?;
    let claims = decode_jwt_payload(full["access_token"].as_str()?)?;
    request_member_id_from_claims(&claims)
}

fn request_member_id_from_claims(claims: &serde_json::Value) -> Option<i64> {
    let positive = |v: &serde_json::Value| -> Option<i64> {
        match v {
            serde_json::Value::Number(n) => n.as_i64(),
            serde_json::Value::String(s) => s.parse().ok(),
            _ => None,
        }
        .filter(|id| *id > 0)
    };
    if let Some(id) = positive(&claims["mid"]) {
        return Some(id);
    }
    let sub: serde_json::Value = serde_json::from_str(claims["sub"].as_str()?).ok()?;
    ["member_id", "memberId"]
        .iter()
        .find_map(|key| positive(&sub[*key]))
}

/// Pulls the member id out of a decoded `sub` claim.
///
/// Takes numbers as well as strings. A member id is a number in every system
/// that produces one, and whether it arrives JSON-quoted is a detail of whoever
/// minted the token — reading only strings is how this returned `None` for a
/// signed-in user, which pins every event to an anonymous id.
fn member_id_from_sub(sub: &serde_json::Value) -> Option<String> {
    ["member_id", "memberId", "uid", "user_id", "account_id"]
        .iter()
        .find_map(|key| match &sub[*key] {
            serde_json::Value::String(value) if !value.is_empty() => Some(value.clone()),
            serde_json::Value::Number(value) => Some(value.to_string()),
            _ => None,
        })
}

/// Member id from a decoded access-token payload: the top-level `mid` claim
/// (what current tokens carry, as a number) first, then the legacy spellings
/// nested in the `sub` JSON. `None` when the token carries none.
fn member_id_from_claims(claims: &serde_json::Value) -> Option<String> {
    match &claims["mid"] {
        serde_json::Value::Number(n) => return Some(n.to_string()),
        serde_json::Value::String(s) if !s.is_empty() => return Some(s.clone()),
        _ => {}
    }
    let sub: serde_json::Value = serde_json::from_str(claims["sub"].as_str()?).ok()?;
    member_id_from_sub(&sub)
}

#[cfg(test)]
mod member_id_claim_tests {
    use super::{member_id_from_claims, request_member_id_from_claims};
    use serde_json::json;

    #[test]
    fn reads_top_level_numeric_mid() {
        let claims = json!({"mid": 3162, "sub": "access_token"});
        assert_eq!(member_id_from_claims(&claims).as_deref(), Some("3162"));
    }

    #[test]
    fn reads_top_level_string_mid() {
        let claims = json!({"mid": "1007833987"});
        assert_eq!(
            member_id_from_claims(&claims).as_deref(),
            Some("1007833987")
        );
    }

    #[test]
    fn falls_back_to_sub_member_id() {
        let claims = json!({"sub": "{\"member_id\":\"42\",\"account_channel\":\"lb\"}"});
        assert_eq!(member_id_from_claims(&claims).as_deref(), Some("42"));
    }

    #[test]
    fn top_level_mid_wins_over_sub() {
        let claims = json!({"mid": 7, "sub": "{\"member_id\":\"42\"}"});
        assert_eq!(member_id_from_claims(&claims).as_deref(), Some("7"));
    }

    #[test]
    fn none_when_no_member_id_anywhere() {
        assert!(member_id_from_claims(&json!({"sub": "access_token"})).is_none());
        assert!(member_id_from_claims(&json!({})).is_none());
    }

    #[test]
    fn request_member_id_reads_mid_and_sub_member_id() {
        assert_eq!(
            request_member_id_from_claims(&json!({"mid": 3162})),
            Some(3162)
        );
        assert_eq!(
            request_member_id_from_claims(&json!({"mid": "3162"})),
            Some(3162)
        );
        let sub = json!({"sub": "{\"member_id\":\"42\"}"});
        assert_eq!(request_member_id_from_claims(&sub), Some(42));
    }

    /// An account or user id must never be sent as `member_id`: without a real
    /// member-id claim the caller has to ask the server instead.
    #[test]
    fn request_member_id_ignores_non_member_claims() {
        let sub = json!({"sub": "{\"account_id\":\"99\",\"uid\":\"98\",\"user_id\":\"97\"}"});
        assert_eq!(request_member_id_from_claims(&sub), None);
    }

    #[test]
    fn request_member_id_rejects_non_positive_ids() {
        assert_eq!(request_member_id_from_claims(&json!({"mid": 0})), None);
        assert_eq!(request_member_id_from_claims(&json!({"mid": -5})), None);
        assert_eq!(request_member_id_from_claims(&json!({"mid": ""})), None);
        // A bad `mid` falls through to `sub`.
        let claims = json!({"mid": 0, "sub": "{\"member_id\":42}"});
        assert_eq!(request_member_id_from_claims(&claims), Some(42));
    }
}

/// [`account_channel`] with a fallback to [`DEFAULT_ACCOUNT_CHANNEL`].
pub fn account_channel_or_default() -> String {
    account_channel().unwrap_or_else(|| DEFAULT_ACCOUNT_CHANNEL.to_owned())
}

/// Persist the invite code to disk.
pub fn save_invite_code(invite_code: &str) -> Result<()> {
    let path = invite_code_file_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("Failed to create config directory")?;
    }
    fs::write(&path, invite_code).context("Failed to write invite code file")?;
    Ok(())
}

fn read_non_empty_file(path: PathBuf) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Read the stored invite code. Returns `None` if not set.
pub fn read_invite_code() -> Option<String> {
    invite_code_file_path().ok().and_then(read_non_empty_file)
}

fn append_query_param(url: &str, key: &str, value: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!(
        "{url}{sep}{key}={}",
        percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC)
    )
}

/// Try to open a URL in the system browser. Returns `true` if launched successfully.
pub fn open_browser(url: &str) -> bool {
    // Like `open::that`, but with the handler's own output discarded: `xdg-open` and
    // friends write to stdout/stderr, and inside a full-screen UI that lands in the
    // middle of the view.
    open::commands(url).into_iter().any(|mut cmd| {
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Device Authorization Flow (RFC 8628).
/// Data centers polled for the device-login token. The `user_code` /
/// `device_code` are created once on the default (AP) server, which syncs the
/// device info to US, so the same `user_code` can be authorized on either DC's
/// web page (the region is chosen during web login). We poll both DCs for the
/// token; the one the user authorized on returns it, and the access token's
/// `us_`/`ap_` prefix identifies the region.
const DEVICE_LOGIN_REGIONS: [longbridge::DcRegion; 2] =
    [longbridge::DcRegion::Ap, longbridge::DcRegion::Us];

/// A pending device-authorization request. Created once on AP and synced to US
/// server-side, so the single `device_code` is valid on both data centers.
struct DeviceAuthorization {
    device_code: String,
    verification_uri_complete: String,
    /// The short code shown on the authorization page (RFC 8628). The complete
    /// URL already carries it; it is read out so a UI can show the reader what to
    /// confirm, and is empty when the server omits it.
    user_code: String,
    interval: u64,
    expires_in: u64,
}

/// Create the device authorization by calling the default (AP) server. The
/// server syncs the `device_code` / `user_code` to US so the same code can be
/// authorized on either DC. No `x-dc-region` header — the default routes to AP.
async fn request_device_authorize(
    http_client: &reqwest::Client,
    oauth_base: &str,
    client_id: &str,
    invite_code: Option<&str>,
    verbose: bool,
) -> Result<DeviceAuthorization> {
    let url = format!("{oauth_base}/device/authorize");
    if verbose {
        eprintln!("POST {url}");
    }
    let mut form: Vec<(&str, &str)> = vec![("client_id", client_id)];
    if let Some(invite_code) = invite_code {
        form.push(("invite-code", invite_code));
    }
    let raw = http_client
        .post(&url)
        .form(&form)
        .send()
        .await
        .context("Device authorization request failed")?;

    let status = raw.status();
    if !status.is_success() {
        let body = raw.text().await.unwrap_or_default();
        anyhow::bail!("Device authorization failed ({status}): {body}");
    }

    let resp = raw
        .json::<serde_json::Value>()
        .await
        .context("Failed to parse device authorization response")?;
    let device_code = resp["device_code"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("No device_code in response"))?
        .to_owned();
    let verification_uri_complete = resp["verification_uri_complete"]
        .as_str()
        .or_else(|| resp["verification_uri"].as_str())
        .unwrap_or_default()
        .to_owned();
    Ok(DeviceAuthorization {
        device_code,
        verification_uri_complete,
        user_code: resp["user_code"].as_str().unwrap_or_default().to_owned(),
        expires_in: resp["expires_in"].as_u64().unwrap_or(300),
        interval: resp["interval"].as_u64().unwrap_or(5),
    })
}

/// Poll `POST /token` on a single data center (selected via the `x-dc-region`
/// header) for the shared `device_code` until it is authorized (returns the
/// token), is rejected, or expires.
/// Poll `POST /token` for a single DC.
///
/// `shared_interval_ms` is shared between both DC pollers so that a `slow_down`
/// response received by either poller increases the rate for both, as required
/// by RFC 8628 §3.5.
///
/// `initial_delay`: when `true`, sleep one interval before the first poll.
/// Used for the secondary (US) poller to give the AP→US device-code replication
/// a moment to complete before the first request.
async fn poll_device_token(
    http_client: &reqwest::Client,
    oauth_base: &str,
    client_id: &str,
    device_code: &str,
    region: longbridge::DcRegion,
    shared_interval_ms: Arc<AtomicU64>,
    expires_in: u64,
    initial_delay: bool,
    verbose: bool,
) -> Result<longbridge::oauth::StoredToken> {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    // Shadow with the header/display form used throughout this function.
    let region = region.as_str();

    let url = format!("{oauth_base}/token");
    let deadline = Instant::now() + Duration::from_secs(expires_in);

    // initial_delay counts as the first iteration's sleep so the US poller doesn't double-sleep.
    let mut skip_loop_sleep = if initial_delay {
        let ms = shared_interval_ms.load(Ordering::Relaxed);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            tokio::time::sleep(Duration::from_millis(ms).min(remaining)).await;
        }
        true
    } else {
        false
    };

    loop {
        // Sleep for at most the remaining time so we don't overshoot the deadline.
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            anyhow::bail!("Device authorization timed out ({region})");
        }
        if skip_loop_sleep {
            skip_loop_sleep = false;
        } else {
            let poll_interval = Duration::from_millis(shared_interval_ms.load(Ordering::Relaxed));
            tokio::time::sleep(poll_interval.min(remaining)).await;
        }

        if verbose {
            eprintln!("POST {url}  grant_type=device_code  x-dc-region={region}");
        }
        let raw = http_client
            .post(&url)
            .header(longbridge::DC_REGION_HEADER, region)
            .form(&[
                ("client_id", client_id),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", device_code),
            ])
            .send()
            .await
            .with_context(|| format!("Token poll request failed ({region})"))?;

        let status = raw.status();
        if status.is_success() {
            let token_resp = raw
                .json::<serde_json::Value>()
                .await
                .with_context(|| format!("Failed to parse token response ({region})"))?;

            let access_token = token_resp["access_token"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("No access_token in token response ({region})"))?;
            let expires_in = token_resp["expires_in"].as_u64().unwrap_or(3600);
            let refresh_token = token_resp["refresh_token"].as_str().map(str::to_owned);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();

            return Ok(longbridge::oauth::StoredToken {
                client_id: client_id.to_string(),
                access_token: access_token.to_string(),
                refresh_token,
                expires_at: now + expires_in,
            });
        }

        let err_resp = raw.json::<serde_json::Value>().await.unwrap_or_default();
        match err_resp["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => {
                // RFC 8628 §3.5: increase interval by at least 5 seconds. Use fetch_max so
                // that if both DC pollers receive slow_down simultaneously each computes
                // current+5000 and fetch_max ensures the final value is current+5000, not
                // current+10000 (which fetch_add would produce from two concurrent callers).
                let current = shared_interval_ms.load(Ordering::Relaxed);
                shared_interval_ms.fetch_max(current + 5000, Ordering::Relaxed);
            }
            Some(other) => anyhow::bail!("Authorization failed ({region}): {other}"),
            None => anyhow::bail!("Unexpected token poll response ({region})"),
        }
    }
}

/// A device-code login in progress: what to show the reader, and what to poll.
///
/// Split out of [`device_login`] so a UI can own the waiting. The CLI prints the
/// URL and blocks; the `ai` chat shows this in a panel and polls in the
/// background, which is the difference between signing in *inside* the chat and
/// being thrown out of it.
pub struct DeviceLogin {
    /// The URL to authorize at, ready to open or paste.
    pub verification_url: String,
    /// The short code shown on that page, for the reader to confirm.
    pub user_code: String,
    /// Whether a browser was opened for them.
    pub browser_opened: bool,
    device_code: String,
    client_id: String,
    interval: u64,
    expires_in: u64,
}

/// Register, request a device authorization, and open the browser.
///
/// Returns as soon as there is something to show; the waiting is
/// [`device_login_wait`].
pub async fn device_login_start(verbose: bool, client_name: Option<String>) -> Result<DeviceLogin> {
    let oauth_base = oauth_base_url();
    let http_client = build_http_client()?;
    let invite_code = read_invite_code();

    let reg = get_or_register_client(&http_client, verbose, client_name).await?;
    let client_id = reg.client_id;

    // Create the device authorization on the default (AP) server; it syncs the
    // device info to US, so the same `user_code` can be authorized on either DC.
    let auth = request_device_authorize(
        &http_client,
        &oauth_base,
        &client_id,
        invite_code.as_deref(),
        verbose,
    )
    .await?;

    // A single, region-neutral verification URL: the user picks their region by
    // logging in on the web, and the synced `user_code` is valid there.
    let verification_url_owned;
    let verification_url = if let Some(ref invite_code) = invite_code {
        verification_url_owned =
            append_query_param(&auth.verification_uri_complete, "invite-code", invite_code);
        verification_url_owned.as_str()
    } else {
        auth.verification_uri_complete.as_str()
    };

    // Deliberately silent: [`device_login`] prints these lines for the CLI, and a
    // full-screen UI draws them itself — printing here put four lines of raw stdout
    // through the middle of the chat's alternate screen.
    let opened = open_browser(verification_url);

    Ok(DeviceLogin {
        verification_url: verification_url.to_string(),
        user_code: auth.user_code.clone(),
        browser_opened: opened,
        device_code: auth.device_code.clone(),
        client_id,
        interval: auth.interval,
        expires_in: auth.expires_in,
    })
}

/// Poll until the device authorization is granted, then save the token.
pub async fn device_login_wait(login: &DeviceLogin, verbose: bool) -> Result<()> {
    let http_client = build_http_client()?;
    let client_id = login.client_id.clone();
    let auth = DeviceAuthLike {
        device_code: login.device_code.clone(),
        interval: login.interval,
        expires_in: login.expires_in,
    };
    // The authorization lands on whichever data center the user logged in to, so
    // poll both DCs in parallel for the shared `device_code`; the first to be
    // authorized wins. The access token carries that DC's `us_`/`ap_` prefix, so
    // subsequent API calls route back to the same data center automatically.
    //
    // `shared_interval_ms`: both pollers read and write the same atomic so that a
    // `slow_down` from either DC increases the rate for both (RFC 8628 §3.5).
    //
    // The AP poller starts immediately; the US poller waits one interval before its
    // first poll to give the AP→US device-code replication time to complete.
    //
    // Each poller talks to its own DC's access point: the US data center is only
    // reachable via `.com`, so on a CN region the US poller must not inherit the
    // `.cn` base the device authorization was created on — it would poll a node
    // with no route to the DC the user may have authorized on.
    let shared_interval_ms = Arc::new(AtomicU64::new(auth.interval.max(1) * 1000));
    let region_bases: Vec<String> = DEVICE_LOGIN_REGIONS
        .iter()
        .map(|&r| oauth_base_url_for_region(r))
        .collect();
    let mut polls: futures::stream::FuturesUnordered<_> = DEVICE_LOGIN_REGIONS
        .iter()
        .enumerate()
        .map(|(i, &region)| {
            Box::pin(poll_device_token(
                &http_client,
                &region_bases[i],
                &client_id,
                &auth.device_code,
                region,
                Arc::clone(&shared_interval_ms),
                auth.expires_in,
                i > 0, // US poller (index 1) waits one interval before first poll
                verbose,
            ))
        })
        .collect();
    // Drain futures one at a time so access_denied surfaces immediately rather
    // than being swallowed by select_ok keeping the other DC alive.
    let mut last_err = anyhow::anyhow!("Device authorization failed: no response");
    let token = loop {
        match polls.next().await {
            None => return Err(last_err),
            Some(Ok(t)) => break t,
            Some(Err(e)) => {
                let msg = e.to_string();
                if msg.contains("access_denied") {
                    return Err(anyhow::anyhow!("Authorization was denied."));
                }
                // Terminal OAuth rejection codes that affect both DCs (device code state
                // is shared). Transient codes (server_error, temporarily_unavailable)
                // should not abort the sibling poller — only bail on permanent rejections.
                let is_terminal_oauth = msg.contains("expired_token")
                    || msg.contains("invalid_client")
                    || msg.contains("invalid_grant");
                if is_terminal_oauth {
                    return Err(anyhow::anyhow!("Device authorization failed: {e:#}"));
                }
                last_err = anyhow::anyhow!("Device authorization failed: {e:#}");
            }
        }
    };

    crate::secure_storage::EncryptedFileTokenStorage
        .save(&token)
        .map_err(|e| anyhow::anyhow!("Failed to save token: {e}"))?;
    Ok(())
}

/// The fields [`device_login_wait`] needs from a device authorization, so the
/// polling code below reads the same whether it came from the request or from a
/// [`DeviceLogin`] handed back to us.
struct DeviceAuthLike {
    device_code: String,
    interval: u64,
    expires_in: u64,
}

/// Sign in with the device flow, printing progress. The CLI's entry point;
/// in-terminal UIs use [`device_login_start`] and [`device_login_wait`] so they can
/// draw the wait themselves.
pub async fn device_login(verbose: bool, client_name: Option<String>) -> Result<()> {
    let login = device_login_start(verbose, client_name).await?;
    println!("Open the following URL in your browser to authorize:");
    println!();
    println!("{}", login.verification_url);
    println!();
    if login.browser_opened {
        println!("Browser opened. Waiting for authorization...");
    } else {
        println!("Waiting for authorization...");
    }
    device_login_wait(&login, verbose).await?;
    println!("Successfully authenticated.");
    Ok(())
}

/// Refresh the access token in-place if it has expired.
///
/// Not expired → returns immediately. Expired → refreshes via HTTP and saves.
/// This runs before `OAuthBuilder::build()` to avoid that SDK's 5-minute
/// browser-callback timeout when it encounters an expired token.
pub async fn refresh_if_expired() -> Result<()> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let storage = crate::secure_storage::EncryptedFileTokenStorage;
    let Some(full) =
        crate::secure_storage::EncryptedFileTokenStorage::load_full(&effective_client_id())
    else {
        return Ok(());
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();

    let expires_at = full["expires_at"].as_u64().unwrap_or(0);
    if expires_at == 0 {
        return Ok(());
    }
    if expires_at > now {
        return Ok(());
    }

    let Some(refresh_token) = full["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
    else {
        return Err(anyhow::anyhow!(
            "No refresh token found. Please run `longbridge auth login` to re-authenticate."
        ));
    };

    let http_client = reqwest::Client::builder()
        .user_agent(concat!("longbridge-terminal/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("Failed to build HTTP client for token refresh")?;

    // The refresh token carries the same `us_…` / `ap_…` data-center prefix as
    // the authorization code it came from: a US token can only be refreshed at
    // `.com`, routed with `x-dc-region`. The prefix is part of the credential
    // the server stores — send it verbatim.
    let dc_region = longbridge::DcRegion::from_credential(&refresh_token).as_str();
    let url = format!("{}/token", oauth_base_url_for(&refresh_token));
    tracing::debug!("Refreshing expired access token via {url} (x-dc-region={dc_region})");

    let dynamic_client_id = effective_client_id();
    // The token endpoint lives on the same OpenAPI host as every API call and
    // spends the same quota; skipping the limiter here puts this POST and the
    // command's first API call closer together than the server's minimum
    // interval allows (code 429003).
    crate::openapi::global_rate_limiter().acquire().await;
    let resp = http_client
        .post(&url)
        .header(longbridge::DC_REGION_HEADER, dc_region)
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
            ("client_id", dynamic_client_id.as_str()),
        ])
        .send()
        .await
        .context("Token refresh request failed — please retry")?;

    let status = resp.status();
    if status.is_success() {
        let mut token_resp = resp
            .json::<serde_json::Value>()
            .await
            .context("Failed to parse token refresh response")?;

        if token_resp["refresh_token"].is_null() || token_resp["refresh_token"].as_str().is_none() {
            token_resp["refresh_token"] = serde_json::Value::String(refresh_token);
        }

        let access_token = token_resp["access_token"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("No access_token in refresh response"))?;
        let expires_in = token_resp["expires_in"].as_u64().unwrap_or(3600);
        let new_refresh = token_resp["refresh_token"].as_str().map(str::to_owned);

        let token = longbridge::oauth::StoredToken {
            client_id: dynamic_client_id.clone(),
            access_token: access_token.to_string(),
            refresh_token: new_refresh,
            expires_at: now + expires_in,
        };
        storage
            .save(&token)
            .map_err(|e| anyhow::anyhow!("Failed to save refreshed token: {e}"))?;

        tracing::debug!("Access token refreshed successfully");
        return Ok(());
    }

    let err_resp = resp.json::<serde_json::Value>().await.unwrap_or_default();
    let error = err_resp["error"].as_str().unwrap_or("unknown");

    if error == "invalid_grant" {
        return Err(anyhow::anyhow!(
            "Refresh token has expired. Please run `longbridge auth login` to re-authenticate."
        ));
    }

    Err(anyhow::anyhow!(
        "Token refresh failed ({status}): {error} — please retry"
    ))
}

/// Authorization Code Flow: opens a browser on this machine and listens on
/// `localhost:CALLBACK_PORT` for the OAuth callback.
pub async fn auth_code_login(client_name: Option<String>) -> Result<()> {
    println!("Opening browser for authorization...");
    println!("Listening on localhost:{CALLBACK_PORT} for the OAuth callback.");
    let invite_code = read_invite_code();

    let http_client = build_http_client()?;
    let reg = get_or_register_client(&http_client, false, client_name).await?;

    let oauth_result = longbridge::oauth::OAuthBuilder::new(&reg.client_id)
        .callback_port(CALLBACK_PORT)
        .token_storage(crate::secure_storage::EncryptedFileTokenStorage)
        .build(|url| {
            let authorization_url = invite_code.as_deref().map_or_else(
                || url.to_string(),
                |invite_code| append_query_param(url, "invite-code", invite_code),
            );
            println!();
            println!("Authorization URL: {authorization_url}");
            println!();
            if !open_browser(&authorization_url) {
                println!("Could not open browser automatically. Please visit the URL above.");
            }
        })
        .await;

    match oauth_result {
        Ok(_) => {
            // Registration was already persisted in get_or_register_client.
            println!("Successfully authenticated.");
            Ok(())
        }
        Err(e) => Err(anyhow::anyhow!("OAuth authorization failed: {e}")),
    }
}

/// Build the ordered exchange candidates for a user-pasted authorization
/// code. The connect page displays codes in a pure-alphanumeric base58 form
/// (raw standard-base64 codes get escaped or truncated by chat apps); legacy
/// pages used an unpadded base64url form. Candidate order: base58-decoded,
/// base64url-restored, the string as pasted. A rejected lookup does not
/// consume the one-time code, so later attempts are safe.
///
/// Mirrors the hosted MCP server's `authenticate` tool — keep the two in
/// sync (both repos pin the same shared test vector).
fn auth_code_candidates(input: &str) -> Vec<String> {
    use base64::Engine as _;
    let raw = input
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`'))
        .to_string();
    if raw.is_empty() {
        return Vec::new();
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(bytes) = bs58::decode(&raw).into_vec() {
        candidates.push(base64::engine::general_purpose::STANDARD.encode(bytes));
    }
    if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&raw) {
        let restored = base64::engine::general_purpose::STANDARD.encode(bytes);
        if !candidates.contains(&restored) {
            candidates.push(restored);
        }
    }
    if !candidates.contains(&raw) {
        candidates.push(raw);
    }
    candidates
}

/// Extract the `client_id` claim from a restored authorization code.
///
/// The Connect AI page issues the code as `base64(JWT.utf8)`, where the JWT
/// payload carries the dynamically-registered `client_id` (one per Agent Name).
/// [`auth_code_candidates`] restores each candidate to that standard-base64
/// form; here we base64-decode it back to the JWT string and read the
/// `client_id` claim. Returns `None` for candidates that are not such a code.
fn client_id_from_code(candidate: &str) -> Option<String> {
    use base64::Engine as _;
    let jwt_bytes = base64::engine::general_purpose::STANDARD
        .decode(candidate)
        .ok()?;
    let jwt = std::str::from_utf8(&jwt_bytes).ok()?;
    decode_jwt_payload(jwt)?["client_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Unpack the base58 "packed agent code" issued by the Connect AI page.
///
/// Layout (pre-base58): `[0x01 version][client_id_len: 1 byte][client_id utf8][code utf8]`.
/// The trailing `code` is the backend's standard-base64 authorization code,
/// sent verbatim to `/token`; the `client_id` (one per Agent Name, registered
/// dynamically) is presented alongside it. Returns `(client_id, code)`, or
/// `None` if the input isn't this packed form.
///
/// Mirrors the web `packAgentAuthCode()` and the hosted MCP `authenticate`
/// tool — keep all three in sync (shared format + test vector).
fn unpack_agent_code(input: &str) -> Option<(String, String)> {
    let raw = input.trim().trim_matches(|c| matches!(c, '"' | '\'' | '`'));
    if raw.is_empty() {
        return None;
    }
    let bytes = bs58::decode(raw).into_vec().ok()?;
    if bytes.len() < 2 || bytes[0] != 0x01 {
        return None;
    }
    let cid_len = bytes[1] as usize;
    if bytes.len() < 2 + cid_len {
        return None;
    }
    let client_id = std::str::from_utf8(&bytes[2..2 + cid_len])
        .ok()?
        .to_string();
    let auth_code = std::str::from_utf8(&bytes[2 + cid_len..]).ok()?.to_string();
    if client_id.is_empty() || auth_code.is_empty() {
        return None;
    }
    Some((client_id, auth_code))
}

/// Agent Auth Code reverse-authorization flow.
///
/// Exchanges a standard OAuth authorization code — generated by the user at
/// <https://open.longbridge.com/connect> (5-minute, single-use) — for an
/// access/refresh token in a single synchronous call. No browser, no polling,
/// no local callback server.
///
/// The pasted code is restored from its chat-safe display form via
/// [`auth_code_candidates`] (base58 / legacy base64url / raw, in order); a
/// rejected lookup does not consume the one-time code, so trying multiple
/// candidates is safe.
///
/// The resulting tokens are written to the same encrypted token cache used by
/// every other login path, so subsequent refresh logic is fully shared.
pub async fn auth_code_exchange_login(code: &str) -> Result<()> {
    let candidates = auth_code_candidates(code);
    if candidates.is_empty() {
        anyhow::bail!(
            "Empty authorization code. Generate one at {} and pass it as \
             `longbridge auth login --auth-code <CODE>`.",
            connect_url()
        );
    }

    // Build the ordered (code, client_id) exchange attempts:
    // 1) the base58 "packed agent code" — client_id + real code packed together
    //    (current Connect AI format); the trailing code is sent to /token.
    // 2) legacy base64(JWT) candidates that carry client_id as a JWT claim — the
    //    candidate itself is both the code and the client_id source.
    let mut attempts: Vec<(String, String)> = Vec::new();
    if let Some((client_id, real_code)) = unpack_agent_code(code) {
        attempts.push((real_code, client_id));
    }
    for candidate in &candidates {
        if let Some(client_id) = client_id_from_code(candidate) {
            attempts.push((candidate.clone(), client_id));
        }
    }

    let http_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("Failed to build HTTP client for authorization code exchange")?;

    // Public client: token endpoint auth method `none` (no client_secret),
    // no PKCE (no code_verifier).
    let redirect_uri = agent_redirect_uri();
    let mut last_rejection: Option<(reqwest::StatusCode, serde_json::Value)> = None;
    let saw_client_id = !attempts.is_empty();
    for (exchange_code, client_id) in &attempts {
        // The authorization code carries its data-center region as a prefix
        // (`us_…` / `ap_…`). It selects both the access point (a `us_` code is
        // only known to `.com`) and the `x-dc-region` routing header. The
        // prefix is part of the stored code — send it verbatim, do not strip it.
        let dc_region = longbridge::DcRegion::from_credential(exchange_code).as_str();
        let url = format!("{}/token", oauth_base_url_for(exchange_code));
        tracing::debug!("Exchanging authorization code via {url} (x-dc-region={dc_region})");
        let send_result = http_client
            .post(&url)
            .header(longbridge::DC_REGION_HEADER, dc_region)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", exchange_code.as_str()),
                ("redirect_uri", redirect_uri.as_str()),
                ("client_id", client_id.as_str()),
            ])
            .send()
            .await;
        let resp = match send_result {
            Ok(resp) => resp,
            // Keep the first definitive rejection instead of failing on a
            // transport error from the fallback attempt.
            Err(_) if last_rejection.is_some() => break,
            Err(e) => {
                return Err(anyhow::Error::new(e).context(
                    "Authorization request failed — check your network connection and try again.",
                ));
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err_resp = resp.json::<serde_json::Value>().await.unwrap_or_default();
            last_rejection = Some((status, err_resp));
            continue;
        }

        let token_resp = resp
            .json::<serde_json::Value>()
            .await
            .context("Failed to parse token response")?;

        let access_token = token_resp["access_token"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("No access_token in token response"))?;
        let expires_in = token_resp["expires_in"].as_u64().unwrap_or(3600);
        let refresh_token = token_resp["refresh_token"].as_str().map(str::to_owned);

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();

        // Persist under the client_id carried in the code. This flow does no
        // dynamic registration of its own, so record the client_id locally too
        // (no management credentials), letting refresh_if_expired's
        // effective_client_id() resolve it on later runs.
        let token = longbridge::oauth::StoredToken {
            client_id: client_id.clone(),
            access_token: access_token.to_string(),
            refresh_token,
            expires_at: now + expires_in,
        };
        crate::secure_storage::EncryptedFileTokenStorage
            .save(&token)
            .map_err(|e| anyhow::anyhow!("Failed to save token: {e}"))?;

        if let Err(e) = save_registration(&ClientRegistration {
            client_id: client_id.clone(),
            registration_access_token: None,
            registration_client_uri: None,
        }) {
            tracing::warn!("Failed to persist client registration for refresh: {e}");
        }

        println!("Successfully authenticated.");
        return Ok(());
    }

    // No candidate was a JWT carrying a client_id — the pasted string isn't a
    // Connect AI code, or predates the Agent Name step.
    if !saw_client_id && last_rejection.is_none() {
        anyhow::bail!(
            "Authorization code does not carry a client_id. Generate a fresh one at {} \
             (enter an Agent Name) and run `longbridge auth login --auth-code <CODE>` again.",
            connect_url()
        );
    }

    // Surface a self-healing hint: an invalid/expired/used code means the agent
    // should ask the user to regenerate one.
    let (status, err_resp) = last_rejection.unwrap_or_default();
    let error = err_resp["error"].as_str().unwrap_or("unknown");
    let description = err_resp["error_description"].as_str().unwrap_or("");

    match error {
        "invalid_grant" | "invalid_request" | "expired_token" | "access_denied" => {
            anyhow::bail!(
                "Authorization code is invalid, expired, or already used. \
                 Please generate a new one at {} \
                 and run `longbridge auth login --auth-code <CODE>` again.",
                connect_url()
            )
        }
        _ => {
            let detail = if description.is_empty() {
                error.to_string()
            } else {
                format!("{error}: {description}")
            };
            anyhow::bail!("Authorization code exchange failed ({status}): {detail}")
        }
    }
}

/// Clear the stored OAuth token (logout).
///
/// Revokes the dynamic client registration on the server (RFC 7592) before
/// deleting the local token file, so the token cannot be reused on other machines.
pub async fn clear_token() -> Result<()> {
    if let Ok(http_client) = build_http_client() {
        revoke_client_registration(&http_client).await;
    }

    let path = token_file_path()?;
    if path.exists() {
        fs::remove_file(&path).context("Failed to delete token file")?;
        tracing::debug!("OAuth token deleted: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod auth_code_tests {
    use super::*;

    // Shared vector with longbridge-mcp: the connect page displays
    // `RKBXES26iL0CdQL85vXz+tSNeoHeqyUuLEz3nVWgqVU=` as
    // `5ctXgj3mEtEHoUBRwJnyURf4EkfA1924fY3o9Njev2zp` (base58).
    const ORIGINAL: &str = "RKBXES26iL0CdQL85vXz+tSNeoHeqyUuLEz3nVWgqVU=";
    const BASE58_FORM: &str = "5ctXgj3mEtEHoUBRwJnyURf4EkfA1924fY3o9Njev2zp";
    const BASE64URL_FORM: &str = "RKBXES26iL0CdQL85vXz-tSNeoHeqyUuLEz3nVWgqVU";

    #[test]
    fn base58_display_form_decodes_to_original_code() {
        assert_eq!(auth_code_candidates(BASE58_FORM)[0], ORIGINAL);
    }

    #[test]
    fn legacy_base64url_form_is_restored() {
        assert!(auth_code_candidates(BASE64URL_FORM).contains(&ORIGINAL.to_string()));
    }

    #[test]
    fn original_base64_passes_through() {
        assert!(auth_code_candidates(ORIGINAL).contains(&ORIGINAL.to_string()));
    }

    #[test]
    fn chat_copy_junk_is_stripped() {
        assert_eq!(
            auth_code_candidates(&format!("  `{BASE58_FORM}`  "))[0],
            ORIGINAL
        );
    }

    #[test]
    fn empty_input_yields_no_candidates() {
        assert!(auth_code_candidates("   ").is_empty());
    }

    // Packed agent code: base58([0x01][cid_len][client_id][ORIGINAL]).
    // Shared format/vector with the web `packAgentAuthCode` and longbridge-mcp.
    const PACKED_CLIENT_ID: &str = "c91cd252-2f89-4024-9c5d-7b1340fc3bd1";
    const PACKED_DISPLAY: &str =
        "F4ep4yfKvDgpZnFUR6T8vm5bCjG65XZKgaTiNWbwTCVPqGw3HCrpDvYuxLUu6uNtn73ht5BKtKS7Fk9WG9MV9V2PYkwSGWoZfoEtFbfCL2f45c8";

    #[test]
    fn unpack_agent_code_extracts_client_id_and_code() {
        let (client_id, code) = unpack_agent_code(PACKED_DISPLAY).expect("should unpack");
        assert_eq!(client_id, PACKED_CLIENT_ID);
        assert_eq!(code, ORIGINAL);
    }

    #[test]
    fn unpack_agent_code_strips_chat_copy_junk() {
        let (client_id, code) =
            unpack_agent_code(&format!("  `{PACKED_DISPLAY}`  ")).expect("should unpack");
        assert_eq!(client_id, PACKED_CLIENT_ID);
        assert_eq!(code, ORIGINAL);
    }

    #[test]
    fn unpack_agent_code_rejects_non_packed() {
        // Legacy base58 display form (no version byte) and empty input → None.
        assert!(unpack_agent_code(BASE58_FORM).is_none());
        assert!(unpack_agent_code("").is_none());
    }

    /// A member id that arrives as a JSON number is still a member id. Reading
    /// only strings reported every signed-in run under an anonymous id.
    #[test]
    fn a_numeric_member_id_is_read() {
        let sub = serde_json::json!({ "account_channel": "lb", "member_id": 1_234_567 });
        assert_eq!(super::member_id_from_sub(&sub), Some("1234567".to_owned()));
    }

    #[test]
    fn a_quoted_member_id_is_read() {
        let sub = serde_json::json!({ "member_id": "1234567" });
        assert_eq!(super::member_id_from_sub(&sub), Some("1234567".to_owned()));
    }

    /// Signed out, or a token that simply carries no member id: both ordinary.
    #[test]
    fn a_sub_without_a_member_id_yields_none() {
        let sub = serde_json::json!({ "account_channel": "lb", "member_id": "" });
        assert_eq!(super::member_id_from_sub(&sub), None);
    }
}

#[cfg(test)]
mod hong_kong_channel_tests {
    use base64::Engine as _;
    use serde_json::json;

    use super::*;

    fn b64url(v: &serde_json::Value) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
    }

    fn token_with(claims: &serde_json::Value) -> String {
        format!(
            "{}.{}.sig",
            b64url(&json!({"alg": "HS256"})),
            b64url(claims)
        )
    }

    fn sub_with(channel: &str) -> String {
        json!({ "member_id": 1, "account_channel": channel }).to_string()
    }

    #[test]
    fn refused_samples() {
        // A payload that needs `=` padding, sent padded in the standard alphabet.
        let padded = {
            let mut filler = String::from("??>");
            let payload = loop {
                let claims = json!({ "ac": "lb", "x": filler });
                let payload = base64::engine::general_purpose::STANDARD.encode(claims.to_string());
                if payload.ends_with('=') {
                    break payload;
                }
                filler.push('~');
            };
            format!("{}.{payload}.sig", b64url(&json!({"alg": "HS256"})))
        };
        let samples = [
            ("ac=lb", Some(token_with(&json!({ "ac": "lb" })))),
            ("ac=lb_hk", Some(token_with(&json!({ "ac": "lb_hk" })))),
            ("ac=LB", Some(token_with(&json!({ "ac": "LB" })))),
            (
                "ac=\" Lb_HK \"",
                Some(token_with(&json!({ "ac": " Lb_HK " }))),
            ),
            (
                "sub.account_channel=lb_hk",
                Some(token_with(&json!({ "sub": sub_with("lb_hk") }))),
            ),
            (
                "top-level account_channel=lb",
                Some(token_with(&json!({ "account_channel": "lb" }))),
            ),
            ("no channel", Some(token_with(&json!({ "mid": 1 })))),
            ("blank channel", Some(token_with(&json!({ "ac": "  " })))),
            ("undecodable", Some("not-a-jwt".to_owned())),
            ("payload not JSON", Some("a.bm90IGpzb24.sig".to_owned())),
            ("padded standard payload", Some(padded)),
            (
                "hk_m_ prefix",
                Some(format!("hk_m_{}", token_with(&json!({ "ac": "lb" })))),
            ),
            ("no token", None),
        ];
        for (name, token) in samples {
            assert!(is_hong_kong_token(token.as_deref()), "{name} is refused");
        }
    }

    #[test]
    fn allowed_samples() {
        // No app id, as on API-key tokens: `lb_papertrading` stays allowed.
        for channel in [
            "lb_sg",
            "lbsg",
            "lbus",
            "lb_us",
            "us_lb_apex",
            "lb_papertrading",
        ] {
            let token = token_with(&json!({ "ac": channel }));
            assert!(!is_hong_kong_token(Some(&token)), "ac={channel} is allowed");
            let token = token_with(&json!({ "sub": sub_with(channel) }));
            assert!(
                !is_hong_kong_token(Some(&token)),
                "sub.account_channel={channel} is allowed"
            );
        }
        let prefixed = format!("hk_m_{}", token_with(&json!({ "ac": "lb_sg" })));
        assert!(
            !is_hong_kong_token(Some(&prefixed)),
            "prefixed lb_sg is allowed"
        );
    }

    fn sub_with_app(channel: &str, app_id: &str) -> String {
        json!({ "member_id": 1, "account_channel": channel, "app_id": app_id }).to_string()
    }

    #[test]
    fn papertrading_on_hong_kong_app() {
        let cases = [
            (
                "lb_papertrading on longbridge",
                json!({ "sub": sub_with_app("lb_papertrading", "longbridge") }),
                true,
            ),
            (
                "mixed case and padding",
                json!({ "sub": sub_with_app("LB_PaperTrading", " Longbridge ") }),
                true,
            ),
            (
                "top-level app_id fallback",
                json!({ "ac": "lb_papertrading", "sub": "user-1", "app_id": "longbridge" }),
                true,
            ),
            (
                "blank sub app_id falls back",
                json!({ "sub": sub_with_app("lb_papertrading", "  "), "app_id": "longbridge" }),
                true,
            ),
            (
                "sub app_id wins over top level",
                json!({
                    "sub": sub_with_app("lb_papertrading", "longbridge_sg"),
                    "app_id": "longbridge",
                }),
                false,
            ),
            (
                "lb_papertrading on longbridge_sg",
                json!({ "sub": sub_with_app("lb_papertrading", "longbridge_sg") }),
                false,
            ),
            (
                "lb_papertrading without app id",
                json!({ "ac": "lb_papertrading", "sub": "user-1" }),
                false,
            ),
            (
                "real lb_sg on longbridge",
                json!({ "sub": sub_with_app("lb_sg", "longbridge") }),
                false,
            ),
            (
                "real lb_hk on longbridge_sg",
                json!({ "sub": sub_with_app("lb_hk", "longbridge_sg") }),
                true,
            ),
        ];
        for (name, claims, expected) in cases {
            assert_eq!(
                is_hong_kong_token(Some(&token_with(&claims))),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn app_id_claim_precedence() {
        let sub_wins = token_with(
            &json!({ "sub": sub_with_app("lb", " longbridge "), "app_id": "longbridge_sg" }),
        );
        assert_eq!(
            app_id_from_token(&sub_wins).as_deref(),
            Some("longbridge"),
            "sub first, trimmed"
        );
        let top_level = token_with(&json!({ "sub": "user-1", "app_id": "longbridge_sg" }));
        assert_eq!(
            app_id_from_token(&top_level).as_deref(),
            Some("longbridge_sg"),
            "top level last"
        );
        let none = token_with(&json!({ "ac": "lb_papertrading" }));
        assert_eq!(app_id_from_token(&none), None, "no app id");
        assert_eq!(app_id_from_token("not-a-jwt"), None, "undecodable");
    }

    #[test]
    fn channel_claim_precedence() {
        let ac_wins =
            token_with(&json!({ "ac": "lb_sg", "sub": sub_with("lb"), "account_channel": "lb" }));
        assert_eq!(
            account_channel_from_token(&ac_wins).as_deref(),
            Some("lb_sg"),
            "ac first"
        );

        let from_sub = token_with(&json!({ "sub": sub_with("lb_sg"), "account_channel": "lb" }));
        assert_eq!(
            account_channel_from_token(&from_sub).as_deref(),
            Some("lb_sg"),
            "sub second"
        );

        let top_level = token_with(&json!({ "sub": "user-1", "account_channel": "lbus" }));
        assert_eq!(
            account_channel_from_token(&top_level).as_deref(),
            Some("lbus"),
            "top level last"
        );
    }

    #[test]
    fn papertrading_needs_every_claim_to_agree() {
        let paper = "lb_papertrading";
        let cases = [
            ("ac only", json!({ "ac": paper }), true),
            ("sub only", json!({ "sub": sub_with(paper) }), true),
            ("top level only", json!({ "account_channel": paper }), true),
            (
                "all three agree",
                json!({ "ac": paper, "sub": sub_with(paper), "account_channel": paper }),
                true,
            ),
            ("case-insensitive", json!({ "ac": "LB_PaperTrading" }), true),
            (
                "ac paper, sub live",
                json!({ "ac": paper, "sub": sub_with("lb") }),
                false,
            ),
            (
                "ac live, sub paper",
                json!({ "ac": "lb", "sub": sub_with(paper) }),
                false,
            ),
            (
                "ac paper, top level live",
                json!({ "ac": paper, "account_channel": "lb_sg" }),
                false,
            ),
            ("live", json!({ "ac": "lb" }), false),
            ("no channel", json!({ "mid": 1 }), false),
        ];
        for (name, claims, expected) in cases {
            assert_eq!(
                is_papertrading_token(&token_with(&claims)),
                expected,
                "{name}"
            );
        }
        assert!(!is_papertrading_token("not-a-jwt"), "undecodable is live");
        let mixed = token_with(&json!({ "ac": "lb", "sub": sub_with(paper) }));
        assert_eq!(
            account_channel_from_token(&mixed).as_deref(),
            Some("lb"),
            "the request channel stays ac-first"
        );
    }

    #[test]
    fn lenient_payload_decoding() {
        // Padded until the standard encoding needs `=` and uses `+` or `/`,
        // so every alphabet / padding combination is actually exercised.
        let mut filler = String::from("\u{fb}\u{ff}>?");
        let claims = loop {
            let claims = json!({ "ac": "lb_sg", "pad": filler });
            let std = base64::engine::general_purpose::STANDARD.encode(claims.to_string());
            if std.ends_with('=') && std.contains(['+', '/']) {
                break claims;
            }
            filler.push('~');
        };
        let raw = claims.to_string();
        for engine in [
            &base64::engine::general_purpose::STANDARD,
            &base64::engine::general_purpose::STANDARD_NO_PAD,
            &base64::engine::general_purpose::URL_SAFE,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        ] {
            let token = format!("h.{}.s", engine.encode(&raw));
            assert_eq!(
                account_channel_from_token(&token).as_deref(),
                Some("lb_sg"),
                "payload `{token}` decodes"
            );
        }
    }
}
