//! GitHub Copilot support: OAuth device-flow key minting plus the transport
//! that keeps its short-lived session token fresh.
//!
//! The device flow mints a bearer token the same way a normal provider's
//! API key would be typed in, except it is fetched via browser
//! authorization instead of pasted. Once minted, Copilot is wired up as a
//! plain HTTP transport pointed at [`BASE_URL`] — no separate CLI flag. The
//! one thing no other provider
//! needs: the long-lived OAuth token is only good for minting; the
//! chat/models bearer must be a ~25-minute session token, exchanged and
//! auto-refreshed by [`CopilotTransport`].

use crate::message::Message;
use crate::transport::r#trait::{
    FinishReason, ModelInfo, ModelResponse, ProviderTransport, ToolSpec,
};
use crate::util::{truncate_utf8, AgentError, Result};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::time::Duration;

/// GitHub Copilot's OpenAI-compatible base URL — a plain HTTP preset like
/// any other provider's.
pub const BASE_URL: &str = "https://api.githubcopilot.com";

/// Whether `base_url` points at the Copilot endpoint (a trailing slash does
/// not change the answer). This is the single definition of "is Copilot" —
/// every other site that needs to special-case it goes through this.
pub fn is_copilot_endpoint(base_url: &str) -> bool {
    base_url.trim_end_matches('/') == BASE_URL
}

/// The long-lived OAuth device-flow token is NOT the Copilot API bearer —
/// GitHub requires exchanging it for a short-lived (~25min) session token
/// via this endpoint on every refresh. Feeding the OAuth token straight to
/// `api.githubcopilot.com` is exactly what silently expired and produced
/// 404s after a few minutes; this exchange (and the auto-refresh wrapper
/// below) is the actual fix.
const TOKEN_EXCHANGE_URL: &str = "https://api.github.com/copilot_internal/v2/token";

/// Copilot's IDE-auth endpoints require an editor identity on every call:
/// without them they 400 with "missing Editor-Version header for IDE auth".
/// These are the values GitHub's API is known to accept from third-party
/// clients (the reference client is VS Code; copilot.vim sends its own editor
/// but still this integration id). Pinned here so the whole contract lives in
/// one place next to the User-Agent rule.
const EDITOR_VERSION: &str = "vscode/1.99.2";
const EDITOR_PLUGIN_VERSION: &str = "copilot-chat/0.27.0";
const COPILOT_INTEGRATION_ID: &str = "vscode-chat";

fn with_ide_headers(b: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
    b.header("Editor-Version", EDITOR_VERSION)
        .header("Editor-Plugin-Version", EDITOR_PLUGIN_VERSION)
        .header("Copilot-Integration-Id", COPILOT_INTEGRATION_ID)
}

/// Every GitHub-facing request needs a User-Agent: GitHub's API rejects
/// header-less requests with 403 "Request forbidden by administrative rules",
/// which is indistinguishable from an auth failure to the caller. reqwest
/// sends no default UA, so every Copilot client gets one here.
fn copilot_client() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("grace/", env!("CARGO_PKG_VERSION")))
}

/// GitHub Copilot OAuth device flow response.
#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
}

/// GitHub OAuth token response.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
}

/// Get a Copilot bearer token, running the OAuth device flow (browser +
/// one-time code) if none is cached yet. This is the "key" step for
/// Copilot — same conceptual step every other provider has, just backed by
/// OAuth instead of manual paste. A freshly minted token is persisted to
/// `~/.grace/.env` right here, so *every* caller (the onboarding wizard,
/// `/model`, `/provider`) gets a durable token with no extra bookkeeping —
/// a token minted but never saved is the "I authorized in my browser but
/// grace forgot" bug.
pub fn get_or_create_token() -> Result<String> {
    if let Ok(token) = std::env::var("GITHUB_COPILOT_TOKEN") {
        if !token.is_empty() {
            return Ok(token);
        }
    }

    let device_code = start_device_flow()?;

    println!("\n🔐 GitHub Copilot Authentication Required");
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!("Please authorize GitHub Copilot in your browser:");
    println!();
    println!("  1. Open: {}", device_code.verification_uri);
    println!("  2. Enter code: {}", device_code.user_code);
    println!();
    println!("Waiting for authorization... (press Ctrl+C to cancel)");

    let token = poll_token(&device_code.device_code)?;
    println!("\n✅ Authentication successful!\n");
    // Per-key upsert (a whole-file rewrite would wipe the other providers'
    // keys). Best-effort: return the token regardless, so an unwritable
    // ~/.grace/.env degrades to a warning, not a failed auth.
    if let Err(e) = crate::config::env::upsert_env_file("GITHUB_COPILOT_TOKEN", &token) {
        eprintln!(
            "[grace] warning: could not save GITHUB_COPILOT_TOKEN to {}: {e}",
            crate::config::env::env_file_path().display()
        );
    }
    // Make the token visible to this process immediately. The .env loader
    // ran at startup, long before this mint existed, so a later
    // get_or_create_token in the SAME session (e.g. /model switching away
    // from Copilot and back) would otherwise miss the file and re-run the
    // browser flow.
    std::env::set_var("GITHUB_COPILOT_TOKEN", &token);
    Ok(token)
}

fn start_device_flow() -> Result<DeviceCodeResponse> {
    let resp = copilot_client()
        .build()
        .unwrap_or_default()
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .form(&[("client_id", "Iv1.b507a08c87ecfe98"), ("scope", "copilot")])
        .send()?
        .json::<DeviceCodeResponse>()?;
    Ok(resp)
}

fn poll_token(device_code: &str) -> Result<String> {
    let max_attempts = 120; // 10 minutes max
    for attempt in 0..max_attempts {
        // The REPL's Ctrl-C handler latches the shared flag; a plain sleep
        // would ignore it and pin the user here for up to 10 minutes.
        if crate::util::interrupt::sleep_interruptibly(Duration::from_secs(5)) {
            return Err(AgentError::Transport(
                "Copilot authorization cancelled by Ctrl-C".to_string(),
            ));
        }
        let resp = copilot_client()
            .build()
            .unwrap_or_default()
            .post("https://github.com/login/oauth/access_token")
            .header("Accept", "application/json")
            .form(&[
                ("client_id", "Iv1.b507a08c87ecfe98"),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()?;

        let status = resp.status();
        let text = resp
            .text()
            .map_err(|e| AgentError::Transport(format!("Failed to read response: {e}")))?;

        if text.contains("authorization_pending") || text.contains("slow_down") {
            continue;
        }
        if text.contains("expired_token") {
            return Err(AgentError::Config("Device code expired".into()));
        }
        if text.contains("access_denied") {
            return Err(AgentError::Config("User denied authorization".into()));
        }
        if !status.is_success() {
            if attempt % 6 == 0 {
                eprintln!("Polling... (attempt {}/{})", attempt + 1, max_attempts);
            }
            continue;
        }

        let token_resp: TokenResponse = serde_json::from_str(&text).map_err(|e| {
            AgentError::Transport(format!(
                "Failed to parse token response: {e}. Raw: {}",
                truncate_utf8(&text, 200)
            ))
        })?;

        if let Some(token) = token_resp.access_token {
            if !token.is_empty() {
                return Ok(token);
            }
        }
    }
    Err(AgentError::Config("Device flow timed out".into()))
}

/// Parse Copilot's `/models` payload into [`ModelInfo`]s, tolerating the
/// shape drift it has historically shown: `{"data": [...]}` or a bare array;
/// per-model `name` optional (falls back to `id`); context window nested under
/// `capabilities.context_window` or flat `context_window`. Pure (no network)
/// so the shape contract is unit-testable. Errors carry a raw JSON snippet so
/// a misbehaving endpoint tells the user what it actually sent.
fn parse_copilot_models(value: &Value) -> Result<Vec<ModelInfo>> {
    let items = if let Some(arr) = value.get("data").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = value.as_array() {
        arr
    } else {
        return Err(AgentError::Transport(format!(
            "Copilot /models response is neither an object with \"data\" nor a bare array. Raw: {}",
            truncate_utf8(&value.to_string(), 300)
        )));
    };

    let mut models = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        // `name` was once required; when absent, the id stands in for it so a
        // model that only reports an id is not silently dropped.
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        let context_window = item
            .get("capabilities")
            .and_then(|c| c.get("context_window"))
            .and_then(Value::as_u64)
            .or_else(|| item.get("context_window").and_then(Value::as_u64))
            .map(|v| v as u32);
        models.push(ModelInfo {
            id: id.to_string(),
            name,
            context_window,
        });
    }
    if models.is_empty() {
        return Err(AgentError::Transport(format!(
            "No models found in Copilot /models response. Raw: {}",
            truncate_utf8(&value.to_string(), 300)
        )));
    }
    Ok(models)
}

/// Fetch Copilot's live model list via its `/models` endpoint. Its response
/// shape nests context window/max-output under `capabilities`, unlike the
/// flat shape most OpenAI-compatible providers use, so this can't share
/// `HttpTransport::list_models` — kept here since it's Copilot-specific.
fn fetch_models(token: &str) -> Result<Vec<ModelInfo>> {
    let client = copilot_client()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| AgentError::Transport(format!("HTTP client error: {e}")))?;
    let resp = with_ide_headers(client.get(format!("{BASE_URL}/models")))
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/json")
        .send()
        .map_err(|e| AgentError::Transport(format!("Copilot models request failed: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .map_err(|e| AgentError::Transport(format!("failed to read Copilot models body: {e}")))?;
    if !status.is_success() {
        return Err(AgentError::Transport(format!(
            "Copilot /models returned {status}: {}",
            truncate_utf8(&text, 300)
        )));
    }
    let value: Value = serde_json::from_str(&text).map_err(|e| {
        AgentError::Transport(format!(
            "invalid JSON in Copilot /models response: {e}. Raw: {}",
            truncate_utf8(&text, 300)
        ))
    })?;
    parse_copilot_models(&value)
}

/// A minted session token plus when it expires (Unix seconds), so the
/// transport can tell "still good" from "must refresh" without another
/// round-trip.
struct SessionToken {
    value: String,
    expires_at: u64,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Exchange the long-lived OAuth token for a short-lived Copilot API
/// session token. This step was missing entirely before — Grace was
/// sending the OAuth token itself as the bearer, which `api.githubcopilot.com`
/// accepts only briefly before every subsequent call 404s. Response shape:
/// `{"token": "...", "expires_at": <unix_secs>, ...}`.
fn exchange_for_session_token(oauth_token: &str) -> Result<SessionToken> {
    let resp = copilot_client()
        .build()
        .unwrap_or_default()
        .get(TOKEN_EXCHANGE_URL)
        .header("Authorization", format!("token {oauth_token}"))
        .header("Accept", "application/json")
        .send()
        .map_err(|e| AgentError::Transport(format!("Copilot token exchange failed: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .map_err(|e| AgentError::Transport(format!("failed to read token exchange body: {e}")))?;
    if !status.is_success() {
        return Err(AgentError::Config(format!(
            "Copilot session-token exchange returned {status}: the OAuth token may be \
             stale or revoked; delete GITHUB_COPILOT_TOKEN from ~/.grace/.env and re-run to \
             re-authenticate. Raw: {}",
            truncate_utf8(&text, 300)
        )));
    }
    let data: Value = serde_json::from_str(&text)
        .map_err(|e| AgentError::Transport(format!("invalid token exchange JSON: {e}")))?;
    let value = data
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| AgentError::Transport("token exchange response missing 'token'".into()))?
        .to_string();
    // Default to a conservative 20-minute lifetime if the field is absent —
    // GitHub's real tokens run ~25min, better to refresh a bit early than late.
    let expires_at = data
        .get("expires_at")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| now_unix() + 1200);
    Ok(SessionToken { value, expires_at })
}

/// Wraps [`crate::transport::http::HttpTransport`]-equivalent behavior for
/// Copilot specifically, because Copilot needs one extra thing no other
/// provider does: the bearer it sends must be refreshed via
/// [`exchange_for_session_token`] roughly every 25 minutes, transparently,
/// with no user-visible re-auth prompt. The long-lived OAuth token (from
/// `get_or_create_token`, persisted in `~/.grace/.env`) is kept only to mint
/// fresh session tokens — it is never sent to the chat endpoint itself.
pub struct CopilotTransport {
    client: reqwest::blocking::Client,
    oauth_token: String,
    session: RefCell<Option<SessionToken>>,
    model: RefCell<String>,
    /// Reasoning-effort hint sent as `reasoning_effort`; `None` sends nothing.
    reasoning_effort: RefCell<Option<String>>,
}

impl CopilotTransport {
    pub fn new(oauth_token: impl Into<String>, model: impl Into<String>) -> Self {
        let client = copilot_client()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Self {
            client,
            oauth_token: oauth_token.into(),
            session: RefCell::new(None),
            model: RefCell::new(model.into()),
            reasoning_effort: RefCell::new(None),
        }
    }

    /// Override the per-request timeout (default 60 s), mirroring
    /// `HttpTransport::with_request_timeout`.
    pub fn with_request_timeout(mut self, secs: u64) -> Self {
        self.client = copilot_client()
            .connect_timeout(Duration::from_secs(10))
            .timeout(crate::transport::http::request_timeout(Some(secs)))
            .build()
            .unwrap_or_default();
        self
    }

    /// Returns a session token guaranteed to be valid for at least 60 more
    /// seconds, refreshing via [`exchange_for_session_token`] if the cached
    /// one is missing or about to expire. This is what makes token refresh
    /// invisible to the user — no re-prompt, no manual re-auth, just a
    /// silent exchange call before whichever request needed it.
    fn valid_session_token(&self) -> Result<String> {
        {
            let cached = self.session.borrow();
            if let Some(tok) = cached.as_ref() {
                if tok.expires_at > now_unix() + 60 {
                    return Ok(tok.value.clone());
                }
            }
        }
        let fresh = exchange_for_session_token(&self.oauth_token)?;
        let value = fresh.value.clone();
        *self.session.borrow_mut() = Some(fresh);
        Ok(value)
    }
}

impl ProviderTransport for CopilotTransport {
    fn name(&self) -> &str {
        "github-copilot"
    }

    fn complete(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
        _model: &str,
    ) -> Result<ModelResponse> {
        let model_owned = self.model.borrow().clone();
        let model = if model_owned.is_empty() {
            "gpt-4o"
        } else {
            model_owned.as_str()
        };
        let body = crate::transport::wire::chat_request_body(
            model,
            messages,
            tools,
            self.reasoning_effort.borrow().as_deref(),
        );

        // One retry after a fresh token exchange if the first attempt gets
        // 401/404 — covers the case where the cached token expired early
        // (clock skew, GitHub shortening the window under load) without
        // making every call pay for two round-trips in the common case.
        let mut token = self.valid_session_token()?;
        let mut resp = with_ide_headers(self.client.post(format!("{BASE_URL}/chat/completions")))
            .bearer_auth(&token)
            .json(&body)
            .send()
            .map_err(|e| AgentError::Transport(format!("Copilot request failed: {e}")))?;
        if resp.status().as_u16() == 401 || resp.status().as_u16() == 404 {
            *self.session.borrow_mut() = None;
            token = self.valid_session_token()?;
            resp = with_ide_headers(
                self.client
                    .post(format!("{BASE_URL}/chat/completions")),
            )
            .bearer_auth(&token)
            .json(&body)
            .send()
            .map_err(|e| AgentError::Transport(format!("Copilot request failed: {e}")))?;
        }
        let status = resp.status();
        let text = resp
            .text()
            .map_err(|e| AgentError::Transport(format!("failed to read response body: {e}")))?;
        if !status.is_success() {
            return Err(AgentError::Transport(format!(
                "Copilot returned {status}: {}",
                truncate_utf8(&text, 500)
            )));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|e| {
            AgentError::Transport(format!(
                "invalid JSON response (status {status}): {e}. Raw: {}",
                truncate_utf8(&text, 500)
            ))
        })?;
        if let Some(err) = parsed.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("provider returned an error")
                .to_string();
            return Err(AgentError::Response(format!("provider error: {msg}")));
        }
        let choice = parsed
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .ok_or_else(|| AgentError::Response("no choices in response".into()))?;
        let msg = choice.get("message").cloned().unwrap_or(Value::Null);
        let finish_reason_str = choice.get("finish_reason").and_then(Value::as_str);
        let mut result = crate::transport::parse_openai_message(&msg, finish_reason_str)?;
        if !result.tool_calls.is_empty() {
            result.finish_reason = FinishReason::ToolCalls;
        }
        result.usage = crate::transport::wire::parse_usage(parsed.get("usage"));
        Ok(result)
    }

    fn set_model(&self, model: &str) {
        *self.model.borrow_mut() = model.to_string();
    }

    fn set_reasoning(&self, level: Option<&str>) {
        *self.reasoning_effort.borrow_mut() = level.map(str::to_string);
    }

    fn current_reasoning(&self) -> Option<String> {
        self.reasoning_effort.borrow().clone()
    }

    fn current_model(&self) -> Option<String> {
        let m = self.model.borrow();
        if m.is_empty() {
            None
        } else {
            Some(m.clone())
        }
    }

    fn set_endpoint(&self, _base_url: &str, _api_key: &str) {
        // Copilot's endpoint is fixed; `/model <provider>` switching to a
        // different provider replaces the whole transport upstream instead.
    }

    fn can_repoint_endpoint(&self) -> bool {
        // The endpoint is fixed by the OAuth identity — `/model` can swap the
        // model name for it, but never point it elsewhere mid-session.
        false
    }

    fn current_base_url(&self) -> Option<String> {
        Some(BASE_URL.to_string())
    }

    fn list_models(&self) -> Result<Vec<ModelInfo>> {
        let token = self.valid_session_token()?;
        fetch_models(&token)
    }

    /// Copilot's `/models` payload carries a real per-model context window,
    /// so prefer it and only fall back to the static table. Best-effort: a
    /// failed lookup returns `None` and the compressor uses its own default
    /// rather than propagating a network error into the agent loop.
    fn context_window(&self) -> Option<u32> {
        let model = self.model.borrow().clone();
        if let Ok(models) = self.list_models() {
            if let Some(found) = models
                .iter()
                .find(|m| m.id == model)
                .and_then(|m| m.context_window)
            {
                return Some(found);
            }
        }
        crate::config::settings::context_window_for(&model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copilot_requests_carry_the_ide_auth_headers() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            // Read until the end of the request headers so nothing is missed
            // to packet splits.
            let mut chunk = [0u8; 1024];
            loop {
                let n = std::io::Read::read(&mut stream, &mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&buf).to_string();
            std::io::Write::write_all(
                &mut stream,
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}",
            )
            .unwrap();
            req
        });
        let resp = with_ide_headers(
            copilot_client()
                .build()
                .unwrap()
                .get(format!("http://{addr}/x")),
        )
        .header("Authorization", "Bearer t")
        .send()
        .unwrap();
        assert!(resp.status().is_success());
        let req = server.join().unwrap().to_ascii_lowercase();
        for expected in [
            "user-agent: grace/",
            "editor-version: vscode/",
            "editor-plugin-version: copilot-chat/",
            "copilot-integration-id: vscode-chat",
        ] {
            assert!(
                req.contains(expected),
                "Copilot's IDE-auth endpoints reject requests missing {expected}; got: {req}"
            );
        }
    }

    #[test]
    fn copilot_reports_its_fixed_endpoint() {
        let t = CopilotTransport::new("tok", "gpt-4o");
        assert_eq!(t.current_base_url().as_deref(), Some(BASE_URL));
    }

    #[test]
    fn a_persisted_token_is_returned_without_the_device_flow() {
        // The path a mid-session /model switch-back takes after the mint
        // set the var: the token must be trusted, not re-authorized.
        let _lock = crate::util::test_support::env_guard();
        let saved = std::env::var("GITHUB_COPILOT_TOKEN").ok();
        std::env::set_var("GITHUB_COPILOT_TOKEN", "test-token");
        let token = get_or_create_token().unwrap();
        match saved {
            Some(v) => std::env::set_var("GITHUB_COPILOT_TOKEN", v),
            None => std::env::remove_var("GITHUB_COPILOT_TOKEN"),
        }
        assert_eq!(token, "test-token");
    }

    #[test]
    fn set_endpoint_is_a_no_op_for_a_fixed_provider() {
        // Copilot cannot be re-pointed; `/model` swaps the whole transport
        // upstream instead. Assert it silently ignores rather than corrupting
        // its own base_url.
        let t = CopilotTransport::new("tok", "gpt-4o");
        t.set_endpoint("https://elsewhere.test/v1", "other");
        assert_eq!(t.current_base_url().as_deref(), Some(BASE_URL));
    }

    #[test]
    fn model_is_swappable_and_reported() {
        let t = CopilotTransport::new("tok", "gpt-4o");
        assert_eq!(t.current_model().as_deref(), Some("gpt-4o"));
        t.set_model("claude-sonnet-4");
        assert_eq!(t.current_model().as_deref(), Some("claude-sonnet-4"));
    }

    #[test]
    fn empty_model_reports_none() {
        let t = CopilotTransport::new("tok", "");
        assert_eq!(t.current_model(), None);
    }

    #[test]
    fn transport_name_identifies_the_provider() {
        let t = CopilotTransport::new("tok", "gpt-4o");
        assert_eq!(t.name(), "github-copilot");
    }

    #[test]
    fn parse_models_accepts_data_arrays_and_nested_capabilities() {
        let value: Value = serde_json::json!({
            "data": [
                {"id": "gpt-4o", "name": "GPT-4o", "capabilities": {"context_window": 128000}},
                {"id": "claude", "capabilities": {"context_window": 200000}},
                {"id": "flat-window", "context_window": 64000}
            ]
        });
        let models = parse_copilot_models(&value).unwrap();
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "gpt-4o");
        assert_eq!(models[0].name, "GPT-4o");
        assert_eq!(models[0].context_window, Some(128_000));
        // `name` absent: falls back to `id` instead of dropping the model.
        assert_eq!(models[1].id, "claude");
        assert_eq!(models[1].name, "claude");
        assert_eq!(models[1].context_window, Some(200_000));
        // Context window accepted at the top level too, not only nested.
        assert_eq!(models[2].context_window, Some(64_000));
    }

    #[test]
    fn parse_models_accepts_a_bare_array() {
        let value: Value = serde_json::json!([
            {"id": "a"},
            {"id": "b", "capabilities": {"context_window": 1}}
        ]);
        let models = parse_copilot_models(&value).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "a");
        assert_eq!(models[1].context_window, Some(1));
    }

    #[test]
    fn parse_models_reports_a_human_readable_error_with_raw_json() {
        // Not an array and no "data" key: the error must carry a raw snippet
        // so the endpoint's real payload is visible, not a bare message.
        let value: Value = serde_json::json!({"error": {"message": "nope"}});
        let err = parse_copilot_models(&value).unwrap_err();
        assert!(err.to_string().contains("neither an object"), "got: {err}");
        assert!(err.to_string().contains("nope"), "raw JSON not in error: {err}");

        // An array whose entries have no ids is also an error, with the array.
        let empty: Value = serde_json::json!([{"name": "x"}]);
        let err = parse_copilot_models(&empty).unwrap_err();
        assert!(err.to_string().contains("No models found"), "got: {err}");
        assert!(err.to_string().contains("\"name\""), "raw JSON not in error: {err}");
    }

    #[test]
    fn parse_models_ignores_entries_without_an_id_but_keeps_good_ones() {
        let value: Value = serde_json::json!({
            "data": [
                {"name": "no-id"},
                {"id": "good", "capabilities": {"context_window": 10}}
            ]
        });
        let models = parse_copilot_models(&value).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "good");
    }
}
