//! The account client's network: our backend's one address (or its
//! TALIA_KEYS_API override for testing), never a redirect elsewhere.

use std::time::Duration;

use async_trait::async_trait;

use super::client::{Method, Request, Response, Transport, Unreachable};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Http {
    api: String,
    client: reqwest::Client,
}

impl Http {
    pub fn new(api: String) -> Option<Self> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()?;
        Some(Self { api, client })
    }
}

#[async_trait]
impl Transport for Http {
    async fn send(&self, request: Request) -> Result<Response, Unreachable> {
        let url = format!("{}{}", self.api, request.path);
        let mut builder = match request.method {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
            Method::Patch => self.client.patch(url),
            Method::Put => self.client.put(url),
            Method::Delete => self.client.delete(url),
        };
        if let Some(token) = &request.bearer {
            builder = builder.bearer_auth(token);
        }
        if let Some(body) = &request.body {
            builder = builder.json(body);
        }
        if let Some(timeout) = request.timeout {
            builder = builder.timeout(timeout);
        }
        let response = builder.send().await.map_err(|e| {
            tracing::warn!("21st Capital account: {}", e.without_url());
            Unreachable
        })?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(|_| Unreachable)?.to_vec();
        Ok(Response { status, body })
    }
}
