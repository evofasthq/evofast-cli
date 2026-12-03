use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

use crate::config::{api_origin, normalise_base_url};
use crate::model::ModelInfo;

#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    api_key: String,
    agent: ureq::Agent,
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
}

#[derive(Deserialize)]
struct PricingList {
    #[serde(default)]
    models: Vec<PricingEntry>,
}

#[derive(Deserialize)]
struct PricingEntry {
    public_model: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    supports_vision: Option<bool>,
    #[serde(default)]
    input_modalities: Option<Vec<String>>,
    #[serde(default)]
    input_usd_micros_per_million: Option<String>,
    #[serde(default)]
    output_usd_micros_per_million: Option<String>,
    #[serde(default)]
    cache_read_usd_micros_per_million: Option<String>,
    #[serde(default)]
    cache_write_5m_usd_micros_per_million: Option<String>,
}

impl ApiClient {
    pub fn new(base_url: &str, api_key: &str) -> Result<Self> {
        let base_url = normalise_base_url(base_url)?;
        if api_key.trim().is_empty() {
            bail!("An API key is required.");
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .new_agent();
        Ok(Self {
            base_url,
            api_key: api_key.trim().to_owned(),
            agent,
        })
    }

    pub fn models(&self) -> Result<Vec<ModelInfo>> {
        let url = format!("{}/models", self.base_url);
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .header("Accept", "application/json")
            .call()
            .map_err(status_error)?;
        let list: ModelList = response
            .body_mut()
            .read_json()
            .with_context(|| format!("Unexpected model list from {url}."))?;
        let mut models: Vec<ModelInfo> = list
            .data
            .into_iter()
            .map(|entry| ModelInfo {
                id: entry.id,
                ..ModelInfo::default()
            })
            .collect();
        models.sort_by(|a, b| a.id.cmp(&b.id));

        if let Ok(Some(pricing)) = self.pricing() {
            let by_id: std::collections::HashMap<&str, &PricingEntry> = pricing
                .iter()
                .map(|entry| (entry.public_model.as_str(), entry))
                .collect();
            for model in &mut models {
                if let Some(entry) = by_id.get(model.id.as_str()) {
                    model.provider = entry.provider.clone();
                    model.context_window = entry.context_window;
                    model.supports_vision = entry.supports_vision;
                    model.input_modalities = entry.input_modalities.clone();
                    model.input_price = price(entry.input_usd_micros_per_million.as_deref());
                    model.output_price = price(entry.output_usd_micros_per_million.as_deref());
                    model.cache_read_price =
                        price(entry.cache_read_usd_micros_per_million.as_deref());
                    model.cache_write_price =
                        price(entry.cache_write_5m_usd_micros_per_million.as_deref());
                }
            }
        }
        Ok(models)
    }

    fn pricing(&self) -> Result<Option<Vec<PricingEntry>>> {
        let origin = api_origin(&self.base_url)?;
        let url = format!("{origin}/api/v1/models/pricing");
        let mut response = match self
            .agent
            .get(&url)
            .header("Accept", "application/json")
            .call()
        {
            Ok(response) => response,
            Err(_) => return Ok(None),
        };
        let list: PricingList = match response.body_mut().read_json() {
            Ok(list) => list,
            Err(_) => return Ok(None),
        };
        Ok(Some(list.models))
    }
}

fn price(value: Option<&str>) -> Option<f64> {
    value
        .and_then(|value| value.parse::<u64>().ok())
        .map(|micros| micros as f64 / 1_000_000.0)
}

fn status_error(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(401 | 403) => {
            anyhow!("The Evofast API key was rejected (HTTP 401/403).")
        }
        ureq::Error::StatusCode(code) => anyhow!("Evofast API returned HTTP {code}."),
        other => anyhow!("Could not reach the Evofast API: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_are_micros_per_million() {
        assert_eq!(price(Some("1500000")), Some(1.5));
        assert_eq!(price(Some("0")), Some(0.0));
        assert_eq!(price(Some("nope")), None);
    }

    #[test]
    fn reads_models_and_merges_public_pricing() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0_u8; 4096];
                let read = stream.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]);
                let body = if request.starts_with("GET /v1/models") {
                    r#"{"object":"list","data":[{"id":"model-b"},{"id":"model-a"}]}"#
                } else {
                    r#"{"models":[{"public_model":"model-a","context_window":200000,"input_usd_micros_per_million":"1500000","output_usd_micros_per_million":"3000000"}]}"#
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        let client = ApiClient::new(&format!("http://{address}/v1"), "evf_sk_test").unwrap();
        let models = client.models().unwrap();
        server.join().unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "model-a");
        assert_eq!(models[0].context_window, Some(200_000));
        assert_eq!(models[0].input_price, Some(1.5));
        assert_eq!(models[1].context_window, None);
    }

    #[test]
    fn base_url_is_normalised_to_v1() {
        assert_eq!(
            normalise_base_url("https://cloud.evofast.net").unwrap(),
            "https://cloud.evofast.net/v1"
        );
        assert_eq!(
            normalise_base_url("https://cloud.evofast.net/v1/").unwrap(),
            "https://cloud.evofast.net/v1"
        );
        assert!(normalise_base_url("http://cloud.evofast.net/v1").is_err());
        assert!(normalise_base_url("http://127.0.0.1:7880").is_ok());
    }
}
