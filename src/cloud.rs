use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::api_origin;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub user_id: String,
    pub email: String,
    pub account_id: String,
    pub account_name: String,
    #[serde(default)]
    pub paid_inference: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeyView {
    pub id: String,
    pub name: String,
    pub origin: String,
    pub prefix: Option<String>,
    pub last_four: Option<String>,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub revoked_at: Option<String>,
    pub archived_at: Option<String>,
    pub allowed_models: Option<Vec<String>>,
    pub last_used_at: Option<String>,
}

#[derive(Deserialize)]
struct KeysBody {
    keys: Vec<KeyView>,
}

#[derive(Deserialize, Serialize)]
pub struct CreatedKey {
    pub key: KeyView,
    pub secret: String,
}

#[derive(Deserialize)]
struct ExchangeBody {
    session_token: String,
}

/// Opaque Cloud session presented as its session cookie, because Cloud authenticates
/// customer APIs from that cookie rather than from an Authorization header.
pub struct CloudSession {
    origin: String,
    token: String,
    agent: ureq::Agent,
}

impl CloudSession {
    pub fn new(origin: &str, token: &str) -> Result<Self> {
        let origin = origin.trim_end_matches('/').to_owned();
        let url = url::Url::parse(&origin).context("Cloud origin is invalid.")?;
        if url.scheme() != "https"
            && !(url.scheme() == "http"
                && matches!(
                    url.host_str(),
                    Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
                ))
        {
            bail!("Cloud origin must be HTTPS, except for loopback.");
        }
        if token.trim().is_empty() {
            bail!("Cloud session token is empty.");
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .new_agent();
        Ok(Self {
            origin,
            token: token.trim().to_owned(),
            agent,
        })
    }

    pub fn session(&self) -> Result<SessionInfo> {
        self.get("/api/v1/session")
    }

    pub fn keys(&self) -> Result<Vec<KeyView>> {
        Ok(self.get::<KeysBody>("/api/v1/keys")?.keys)
    }

    pub fn create_key(&self, name: &str) -> Result<CreatedKey> {
        let body = serde_json::json!({
            "name": name,
            "expires_at": null,
            "allowed_models": null,
        });
        self.post("/api/v1/keys", &body)
    }

    pub fn revoke_key(&self, id: &str) -> Result<KeyView> {
        let body = serde_json::json!({});
        #[derive(Deserialize)]
        struct Revoked {
            key: KeyView,
        }
        let revoked: Revoked = self.post(&format!("/api/v1/keys/{id}/revoke"), &body)?;
        Ok(revoked.key)
    }

    pub fn balance(&self) -> Result<serde_json::Value> {
        self.get("/api/v1/billing/topup/balance")
    }

    /// Revoke this session server-side. Cloud requires a same-origin Origin
    /// header on logout even when the caller is not a browser.
    pub fn logout(&self) -> Result<()> {
        let url = format!("{}/api/v1/session/logout", self.origin);
        self.agent
            .post(&url)
            .header("Cookie", format!("{}={}", self.cookie_name(), self.token))
            .header("Origin", &self.origin)
            .send_empty()
            .map_err(cloud_error)?;
        Ok(())
    }

    pub fn usage(&self, days: u32) -> Result<serde_json::Value> {
        self.get(&format!("/api/v1/usage/overview?days={days}"))
    }

    pub fn usage_breakdown(&self, days: u32) -> Result<serde_json::Value> {
        self.get(&format!("/api/v1/usage/breakdown?days={days}"))
    }

    fn cookie_name(&self) -> &'static str {
        if self.origin.starts_with("https://") {
            "__Host-evofast_session"
        } else {
            "evofast_session"
        }
    }

    fn get<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.origin, path);
        let mut response = self
            .agent
            .get(&url)
            .header("Cookie", format!("{}={}", self.cookie_name(), self.token))
            .header("Accept", "application/json")
            .call()
            .map_err(cloud_error)?;
        response
            .body_mut()
            .read_json()
            .with_context(|| format!("Unexpected Cloud response from {url}."))
    }

    fn post<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T> {
        let url = format!("{}{}", self.origin, path);
        let mut response = self
            .agent
            .post(&url)
            .header("Cookie", format!("{}={}", self.cookie_name(), self.token))
            .header("Origin", &self.origin)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send_json(body)
            .map_err(cloud_error)?;
        response
            .body_mut()
            .read_json()
            .with_context(|| format!("Unexpected Cloud response from {url}."))
    }
}

/// Exchange a one-time loopback handoff code for a Cloud session token.
pub fn exchange_code(origin: &str, code: &str) -> Result<String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .new_agent();
    let url = format!("{}/api/v1/auth/cli/exchange", origin.trim_end_matches('/'));
    let mut response = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send_json(serde_json::json!({ "code": code }))
        .map_err(cloud_error)?;
    let body: ExchangeBody = response
        .body_mut()
        .read_json()
        .context("Cloud did not return a CLI session.")?;
    Ok(body.session_token)
}

pub fn cli_login_supported(origin: &str) -> bool {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .new_agent();
    let url = format!("{origin}/api/v1/auth/cli/exchange");
    let result = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send_json(serde_json::json!({ "code": "a".repeat(43) }));
    !matches!(result, Err(ureq::Error::StatusCode(404)))
}

pub fn origin_for(base_url: &str) -> Result<String> {
    api_origin(base_url)
}

fn cloud_error(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(401) => {
            anyhow!("Cloud session is missing or expired. Run `evofast login` again.")
        }
        ureq::Error::StatusCode(404) => {
            anyhow!("This Cloud deployment does not expose the CLI sign-in exchange endpoint.")
        }
        ureq::Error::StatusCode(code) => anyhow!("Cloud returned HTTP {code}."),
        other => anyhow!("Could not reach Cloud: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_name_follows_the_origin_scheme() {
        let secure = CloudSession::new("https://cloud.evofast.net", "token").unwrap();
        assert_eq!(secure.cookie_name(), "__Host-evofast_session");
        let local = CloudSession::new("http://127.0.0.1:7880", "token").unwrap();
        assert_eq!(local.cookie_name(), "evofast_session");
    }

    #[test]
    fn origin_must_be_https_or_loopback() {
        assert!(CloudSession::new("http://cloud.evofast.net", "token").is_err());
        assert!(CloudSession::new("https://cloud.evofast.net", "").is_err());
    }
}
