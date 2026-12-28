use std::{collections::HashMap, sync::Arc, time::Duration};

use bookmark_core::{
    Error, Result,
    ai::{ApiKeyInfo, Credits, Price},
    ports::SecretStore,
};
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
    pub(crate) image_prices: OnceCell<HashMap<String, Price>>,
    /// Every text model, and whether it can look at pictures.
    pub(crate) sight: OnceCell<HashMap<String, bool>>,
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
            image_prices: OnceCell::new(),
            sight: OnceCell::new(),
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
        self.authorised(client.post(self.url(path)))
    }

    pub(crate) fn authorised(&self, request: RequestBuilder) -> Result<RequestBuilder> {
        let key = self.secrets.api_key()?.ok_or(Error::MissingApiKey)?;
        Ok(request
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
            #[serde(default)]
            usage_daily: f64,
            #[serde(default)]
            usage_weekly: f64,
            #[serde(default)]
            usage_monthly: f64,
            limit: Option<f64>,
            limit_remaining: Option<f64>,
            limit_reset: Option<String>,
            free_model_daily_requests: Option<FreeRequests>,
        }
        #[derive(Deserialize)]
        struct FreeRequests {
            used: u64,
            limit: u64,
        }
        let request = self.get("/key").bearer_auth(key.trim());
        let Body { data } = json(send(request).await?).await?;
        Ok(ApiKeyInfo {
            label: data.label,
            usage: data.usage,
            usage_daily: data.usage_daily,
            usage_weekly: data.usage_weekly,
            usage_monthly: data.usage_monthly,
            limit: data.limit,
            limit_remaining: data.limit_remaining,
            limit_reset: data.limit_reset,
            free_requests: data.free_model_daily_requests.map(|free| (free.used, free.limit)),
        })
    }

    /// Money on the account of a key. Some keys of organisations may not ask.
    pub async fn credits(&self, key: &str) -> Result<Credits> {
        #[derive(Deserialize)]
        struct Body {
            data: Data,
        }
        #[derive(Deserialize)]
        struct Data {
            total_credits: f64,
            total_usage: f64,
        }
        let request = self.get("/credits").bearer_auth(key.trim());
        let Body { data } = json(send(request).await?).await?;
        Ok(Credits { purchased: data.total_credits, used: data.total_usage })
    }
}

pub(crate) async fn send(request: RequestBuilder) -> Result<Response> {
    check(request.send().await.map_err(network)?).await
}

/// Turns an answer that reports a failure into an error.
pub(crate) async fn check(response: Response) -> Result<Response> {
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
