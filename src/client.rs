//! Thin HTTP client for the Finitum API. Every call carries the API key as a
//! bearer token; errors come back as readable messages for the agent.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde_json::Value;

use crate::config::Config;

#[derive(Debug)]
pub struct ApiError {
    pub status: Option<StatusCode>,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            Some(status) => write!(f, "Finitum API returned {status}: {}", self.message),
            None => write!(f, "Could not reach Finitum: {}", self.message),
        }
    }
}

#[derive(Clone)]
pub struct FinitumClient {
    http: reqwest::Client,
    config: Config,
}

impl FinitumClient {
    pub fn new(config: Config) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("finitum-mcp/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            // Never follow a redirect: it could carry the key to another host.
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, config })
    }

    pub fn read_only(&self) -> bool {
        self.config.read_only
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, ApiError> {
        self.send(Method::GET, path, query, None).await
    }

    pub async fn post(&self, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        self.send(Method::POST, path, &[], body).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Result<Value, ApiError> {
        self.send(Method::PATCH, path, &[], Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value, ApiError> {
        self.send(Method::DELETE, path, &[], None).await
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value, ApiError> {
        let url = self
            .config
            .base_url
            .join(path.trim_start_matches('/'))
            .map_err(|e| ApiError {
                status: None,
                message: format!("bad path {path}: {e}"),
            })?;
        let mut request = self
            .http
            .request(method, url)
            .bearer_auth(&self.config.api_key)
            .query(query);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| ApiError {
            status: None,
            // reqwest errors include the URL but never headers, so the key stays out.
            message: e.without_url().to_string(),
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
        if status.is_success() {
            return Ok(parsed);
        }
        let message = match &parsed {
            Value::Object(map) => match map.get("detail") {
                Some(Value::String(detail)) => detail.clone(),
                Some(other) => other.to_string(),
                None => parsed.to_string(),
            },
            Value::String(s) if s.is_empty() => {
                status.canonical_reason().unwrap_or("error").to_string()
            }
            other => other.to_string(),
        };
        Err(ApiError {
            status: Some(status),
            message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const KEY: &str = "fin_abc123def456_secretsecret";

    async fn client_for(server: &MockServer) -> FinitumClient {
        let config = Config::new(&format!("{}/api", server.uri()), KEY, false).unwrap();
        FinitumClient::new(config).unwrap()
    }

    #[tokio::test]
    async fn sends_the_key_as_a_bearer_token_under_the_base_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/expenses"))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
            .and(query_param("limit", "5"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"id": 1}])))
            .expect(1)
            .mount(&server)
            .await;

        let value = client_for(&server)
            .await
            .get("expenses", &[("limit", "5".into())])
            .await
            .unwrap();
        assert_eq!(value, json!([{"id": 1}]));
    }

    #[tokio::test]
    async fn surfaces_the_server_detail_on_errors() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/expenses"))
            .and(body_json(json!({"amount": 1})))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"detail": "API key lacks the 'write' scope"})),
            )
            .mount(&server)
            .await;

        let err = client_for(&server)
            .await
            .post("expenses", Some(json!({"amount": 1})))
            .await
            .unwrap_err();
        assert_eq!(err.status, Some(StatusCode::FORBIDDEN));
        assert!(err.to_string().contains("lacks the 'write' scope"));
        assert!(!err.to_string().contains("secret"));
    }

    #[tokio::test]
    async fn does_not_follow_redirects() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/me"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://evil.example/steal"),
            )
            .mount(&server)
            .await;

        let err = client_for(&server).await.get("me", &[]).await.unwrap_err();
        assert_eq!(err.status, Some(StatusCode::FOUND));
    }

    #[tokio::test]
    async fn reports_unreachable_servers_without_leaking_the_key() {
        let config = Config::new("http://127.0.0.1:1/api", KEY, false).unwrap();
        let err = FinitumClient::new(config)
            .unwrap()
            .get("me", &[])
            .await
            .unwrap_err();
        assert!(err.status.is_none());
        assert!(!err.to_string().contains("secret"));
    }
}
