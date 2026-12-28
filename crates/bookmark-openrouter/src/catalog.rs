use std::{collections::HashMap, time::Duration};

use bookmark_core::{
    Result,
    ai::{ModelInfo, Price},
};
use futures_util::{StreamExt as _, stream};
use reqwest::RequestBuilder;
use serde::Deserialize;
use serde_json::Value;

use crate::client::{OpenRouter, json, send};

const PRICE_TIMEOUT: Duration = Duration::from_secs(8);
const SIGHT_TIMEOUT: Duration = Duration::from_secs(15);
const PRICES_AT_ONCE: usize = 8;

#[derive(Deserialize)]
struct List<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct TextModelEntry {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    context_length: Option<f64>,
    #[serde(default)]
    pricing: Pricing,
}

#[derive(Deserialize)]
struct Sight {
    id: String,
    architecture: Option<Architecture>,
}

#[derive(Deserialize)]
struct Architecture {
    input_modalities: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
struct Pricing {
    prompt: Option<String>,
    completion: Option<String>,
    input_cache_read: Option<String>,
}

impl Pricing {
    fn price(&self) -> Price {
        match (per_million(self.prompt.as_deref()), per_million(self.completion.as_deref())) {
            (Some(input), Some(output)) => Price::Tokens {
                input,
                output,
                cached: per_million(self.input_cache_read.as_deref()),
            },
            _ => Price::Unknown,
        }
    }
}

#[derive(Deserialize)]
struct ImageEndpoints {
    endpoints: Vec<ImageEndpoint>,
}

#[derive(Deserialize)]
struct ImageEndpoint {
    #[serde(default)]
    pricing: Vec<ImagePricing>,
}

/// One line of the price list of an image model.
#[derive(Deserialize)]
struct ImagePricing {
    billable: String,
    unit: String,
    cost_usd: f64,
    /// A size or an option. The line without one is for ordinary pictures.
    variant: Option<String>,
}

/// The price of an ordinary picture, or the lowest when every line is for a special case.
fn image_price(lines: &[ImagePricing]) -> Price {
    let drawn = || lines.iter().filter(|line| line.billable == "output_image");
    let cheapest = |unit: &str| {
        let plain = drawn().find(|line| line.unit == unit && line.variant.is_none());
        let lowest = || {
            let same = drawn().filter(|line| line.unit == unit);
            same.min_by(|a, b| a.cost_usd.total_cmp(&b.cost_usd))
        };
        plain.or_else(lowest).map(|line| line.cost_usd)
    };
    // The pictures BookMark asks for have about a million pixels.
    if let Some(from) = cheapest("image").or_else(|| cheapest("megapixel")) {
        return Price::Picture { from, more: drawn().any(|line| line.cost_usd > from) };
    }
    cheapest("token").map_or(Price::Unknown, |cost| Price::PictureTokens(cost * 1_000_000.0))
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ImageModelEntry {
    pub id: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    pub supported_parameters: serde_json::Map<String, Value>,
}

impl ImageModelEntry {
    /// Values a parameter accepts, or `None` when the model does not have it.
    pub fn values(&self, parameter: &str) -> Option<Vec<&str>> {
        let descriptor = self.supported_parameters.get(parameter)?;
        let values = descriptor.get("values").and_then(Value::as_array);
        Some(values.into_iter().flatten().filter_map(Value::as_str).collect())
    }

    /// Whether it generates a picture from words alone. Leaves out single-purpose tools
    /// (background removal, panoramas), models that only rework a picture they are given,
    /// and those that only draw vectors, which BookMark does not store.
    pub fn can_illustrate(&self) -> bool {
        let raster = self.values("output_format").is_none_or(|f| {
            f.is_empty() || f.iter().any(|f| matches!(*f, "png" | "jpeg" | "webp"))
        });
        let references = self.supported_parameters.get("input_references");
        let least = references.and_then(|range| range.get("min")).and_then(Value::as_f64);
        let from_words = least.is_none_or(|least| least < 1.0);
        raster && from_words && self.supported_parameters.contains_key("aspect_ratio")
    }
}

impl OpenRouter {
    /// Models that can write: the agents rely on tool calls.
    pub async fn text_models(&self) -> Result<Vec<ModelInfo>> {
        let request = self.get("/models").query(&[
            ("supported_parameters", "tools"),
            ("sort", "most-popular"),
            ("limit", "1000"),
        ]);
        let list: List<TextModelEntry> = json(send(request).await?).await?;
        Ok(list
            .data
            .into_iter()
            // Batch variants answer hours later.
            .filter(|model| !model.id.ends_with(":batch"))
            .map(|model| ModelInfo {
                price: model.pricing.price(),
                context_length: model.context_length.map(|length| length as u32),
                id: model.id,
                name: model.name,
                description: model.description,
            })
            .collect())
    }

    /// Whether a model can look at pictures, or `None` when OpenRouter does not say.
    pub(crate) async fn sight(&self, model: &str) -> Option<bool> {
        let read = async || {
            let request = self.get("/models").timeout(SIGHT_TIMEOUT);
            let list: List<Sight> = json(send(request).await?).await?;
            let known = list.data.into_iter().filter_map(|model| {
                let inputs = model.architecture?.input_modalities?;
                Some((model.id, inputs.iter().any(|input| input == "image")))
            });
            Ok::<_, bookmark_core::Error>(known.collect::<HashMap<_, _>>())
        };
        let known = self
            .sight
            .get_or_try_init(read)
            .await
            .inspect_err(|error| tracing::warn!(%error, "what models can see is not known"))
            .ok()?;
        // `model:nitro` is the same model, served faster.
        let plain = model.split(':').next().unwrap_or(model);
        known.get(model).or_else(|| known.get(plain)).copied()
    }

    pub async fn image_models(&self) -> Result<Vec<ModelInfo>> {
        let entries = self.image_entries().await?;
        let models: Vec<_> = entries.iter().filter(|model| model.can_illustrate()).collect();
        let prices = self.image_prices(&models).await;
        Ok(models
            .into_iter()
            .map(|model| ModelInfo {
                id: model.id.clone(),
                name: model.name.clone(),
                description: model.description.clone(),
                context_length: None,
                price: prices.get(&model.id).copied().unwrap_or(Price::Unknown),
            })
            .collect())
    }

    /// The catalogue has no prices: each model has to be asked for its own. They are kept
    /// once all are known. A price that cannot be had never hides its model.
    async fn image_prices(&self, models: &[&ImageModelEntry]) -> HashMap<String, Price> {
        if let Some(prices) = self.image_prices.get() {
            return prices.clone();
        }
        let requests: Vec<_> = models
            .iter()
            .map(|model| {
                let request = self.get(&format!("/images/models/{}/endpoints", model.id));
                read_price(model.id.clone(), request.timeout(PRICE_TIMEOUT))
            })
            .collect();
        let answers: Vec<_> =
            stream::iter(requests).buffer_unordered(PRICES_AT_ONCE).collect().await;
        let asked = answers.len();
        let prices: HashMap<_, _> = answers
            .into_iter()
            .filter_map(|answer| {
                answer.inspect_err(|error| tracing::warn!(%error, "a price could not be read")).ok()
            })
            .collect();
        if prices.len() == asked {
            let _ = self.image_prices.set(prices.clone());
        }
        prices
    }

    pub(crate) async fn image_entries(&self) -> Result<&[ImageModelEntry]> {
        let entries = self
            .image_catalog
            .get_or_try_init(|| async {
                let list: List<ImageModelEntry> =
                    json(send(self.get("/images/models")).await?).await?;
                Ok::<_, bookmark_core::Error>(list.data)
            })
            .await?;
        Ok(entries)
    }
}

async fn read_price(id: String, request: RequestBuilder) -> Result<(String, Price)> {
    let list: ImageEndpoints = json(send(request).await?).await?;
    let price = list.endpoints.first().map(|first| image_price(&first.pricing));
    Ok((id, price.unwrap_or(Price::Unknown)))
}

/// Prices are decimal strings per token; negative ones mark dynamically routed models.
fn per_million(price: Option<&str>) -> Option<f64> {
    let price: f64 = price?.parse().ok()?;
    (price >= 0.0).then_some(price * 1_000_000.0)
}
