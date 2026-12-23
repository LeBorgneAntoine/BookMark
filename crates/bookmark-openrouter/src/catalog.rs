use bookmark_core::{Result, ai::ModelInfo};
use serde::Deserialize;
use serde_json::Value;

use crate::client::{OpenRouter, json, send};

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

#[derive(Default, Deserialize)]
struct Pricing {
    prompt: Option<String>,
    completion: Option<String>,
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

    /// Leaves out single-purpose tools (background removal, panoramas) and models that
    /// only draw vectors, which BookMark does not store.
    fn can_illustrate(&self) -> bool {
        let raster = self.values("output_format").is_none_or(|f| {
            f.is_empty() || f.iter().any(|f| matches!(*f, "png" | "jpeg" | "webp"))
        });
        raster && self.supported_parameters.contains_key("aspect_ratio")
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
                input_price: per_million(model.pricing.prompt.as_deref()),
                output_price: per_million(model.pricing.completion.as_deref()),
                context_length: model.context_length.map(|length| length as u32),
                id: model.id,
                name: model.name,
                description: model.description,
            })
            .collect())
    }

    pub async fn image_models(&self) -> Result<Vec<ModelInfo>> {
        Ok(self
            .image_entries()
            .await?
            .iter()
            .filter(|model| model.can_illustrate())
            .map(|model| ModelInfo {
                id: model.id.clone(),
                name: model.name.clone(),
                description: model.description.clone(),
                context_length: None,
                input_price: None,
                output_price: None,
            })
            .collect())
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

/// Prices are decimal strings per token; negative ones mark dynamically routed models.
fn per_million(price: Option<&str>) -> Option<f64> {
    let price: f64 = price?.parse().ok()?;
    (price >= 0.0).then_some(price * 1_000_000.0)
}
