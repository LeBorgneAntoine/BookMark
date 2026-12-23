use std::{sync::Arc, time::Duration};

use bookmark_core::{Error, Result, ai::ApiKeyInfo, ports::SecretStore};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use tokio::sync::OnceCell;

use crate::catalog::ImageModelEntry;

const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
const APP_URL: &str = "https://github.com/LeBorgneAntoine/BookMark";
const APP_TITLE: &str = "BookMark";

/// Longest silence tolerated on a connection. OpenRouter sends keep-alive comments
/// while a model is thinking, so this only fires on a dead connection.
const READ_TIMEOUT: Duration = Duration::from_secs(90);
/// Image requests send nothing until the picture is ready.
pub(crate) const IMAGE_TIMEOUT: Duration = Duration::from_secs(300);

pub struct OpenRouter {
    http: reqwest::Client,
    /// Separate client without a read timeout, for image requests.
    pub(crate) slow_http: reqwest::Client,
    base_url: String,
    secrets: Arc<dyn SecretStore>,
    pub(crate) image_catalog: OnceCell<Vec<ImageModelEntry>>,
}

#[derive(Deserialize)]
pub(crate) struct ApiError {
    #[serde(default)]
    pub code: serde_json::Value,
    #[serde(default)]
    pub message: String,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ApiError,
}

impl OpenRouter {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Result<Self> {
        Self::with_base_url(secrets, DEFAULT_BASE_URL)
    }

    pub fn with_base_url(secrets: Arc<dyn SecretStore>, base_url: &str) -> Result<Self> {
        let builder = || reqwest::Client::builder().connect_timeout(Duration::from_secs(15));
        Ok(Self {
            http: builder().read_timeout(READ_TIMEOUT).build().map_err(network)?,
            slow_http: builder().timeout(IMAGE_TIMEOUT).build().map_err(network)?,
            base_url: base_url.trim_end_matches('/').to_owned(),
            secrets,
            image_catalog: OnceCell::new(),
        })
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    /// The model catalogues are public, so they are requested without the key.
    pub(crate) fn get(&self, path: &str) -> RequestBuilder {
        self.http.get(self.url(path))
    }

    pub(crate) fn post(&self, client: &reqwest::Client, path: &str) -> Result<RequestBuilder> {
        let key = self.secrets.api_key()?.ok_or(Error::MissingApiKey)?;
        Ok(client
            .post(self.url(path))
            .bearer_auth(key)
            .header("HTTP-Referer", APP_URL)
            .header("X-OpenRouter-Title", APP_TITLE))
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Asks OpenRouter about a key. Fails with [`Error::Unauthorized`] when it is invalid.
    pub async fn check_key(&self, key: &str) -> Result<ApiKeyInfo> {
        #[derive(Deserialize)]
        struct Body {
            data: Data,
        }
        #[derive(Deserialize)]
        struct Data {
            #[serde(default)]
            label: String,
            #[serde(default)]
            usage: f64,
            limit_remaining: Option<f64>,
        }
        let request = self.get("/key").bearer_auth(key.trim());
        let body: Body = json(send(request).await?).await?;
        Ok(ApiKeyInfo {
            label: body.data.label,
            usage: body.data.usage,
            limit_remaining: body.data.limit_remaining,
        })
    }
}

pub(crate) async fn send(request: RequestBuilder) -> Result<Response> {
    let response = request.send().await.map_err(network)?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ErrorBody>(&body).map(|b| b.error.message);
    Err(api_error(status.as_u16(), message.unwrap_or_else(|_| status.to_string())))
}

pub(crate) async fn json<T: serde::de::DeserializeOwned>(response: Response) -> Result<T> {
    let bytes = response.bytes().await.map_err(network)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| Error::Provider(format!("unexpected response: {error}")))
}

pub(crate) fn api_error(status: u16, message: String) -> Error {
    match StatusCode::from_u16(status) {
        Ok(StatusCode::UNAUTHORIZED) => Error::Unauthorized,
        Ok(StatusCode::PAYMENT_REQUIRED) => Error::PaymentRequired,
        Ok(StatusCode::FORBIDDEN) => Error::Refused(message),
        Ok(StatusCode::TOO_MANY_REQUESTS) => Error::RateLimited,
        _ => Error::Provider(message),
    }
}

pub(crate) fn network(error: reqwest::Error) -> Error {
    // The URL is dropped so request details never reach the logs.
    Error::Network(error.without_url().to_string())
}
