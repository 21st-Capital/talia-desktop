//! The account client's network: our backend's one address (or its
//! TALIA_KEYS_API override for testing), never a redirect elsewhere.

use std::time::Duration;

use async_trait::async_trait;

use super::client::{Method, Request, Response, Transport, Unreachable};
use crate::services::http::{read_capped, MAX_ANSWER_BYTES};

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
        // Talia: an answer larger than the request allows is no answer
        // (decided 2026-12-01).
        let max = request.max_bytes.unwrap_or(MAX_ANSWER_BYTES);
        let body = read_capped(response, max).await.map_err(|e| {
            tracing::warn!("21st Capital account: answer not read ({e:?})");
            Unreachable
        })?;
        Ok(Response { status, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::http::answer_once;

    #[tokio::test]
    async fn an_answer_over_the_requests_cap_is_no_answer() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let body = br#"{"ok":true}"#.to_vec();
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());

        let http = Http::new(answer_once(head.clone(), body.clone()).await).unwrap();
        let answer = http.send(Request::get("/")).await.unwrap();
        assert_eq!(answer.body, body);

        let http = Http::new(answer_once(head, body).await).unwrap();
        let mut request = Request::get("/");
        request.max_bytes = Some(4);
        assert_eq!(http.send(request).await, Err(Unreachable));
    }
}
