use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use bookmark_core::{
    Error, Result,
    ai::{GeneratedImage, ImageModel, ImageRequest, ImageShape},
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    client::{OpenRouter, json as read_json, send},
    usage::UsageEntry,
};

#[derive(Deserialize)]
struct ImageResponse {
    data: Vec<ImageData>,
    usage: Option<UsageEntry>,
}

#[derive(Deserialize)]
struct ImageData {
    b64_json: String,
}

#[async_trait]
impl ImageModel for OpenRouter {
    async fn generate(&self, request: ImageRequest) -> Result<GeneratedImage> {
        let mut body = json!({
            "model": request.model,
            "prompt": request.prompt,
            "response_format": "b64_json",
        });
        // Models differ in the parameters they accept, so ask only for what this one lists.
        let entries = self.image_entries().await?;
        if let Some(entry) = entries.iter().find(|entry| entry.id == request.model) {
            if !entry.can_illustrate() {
                return Err(Error::CannotDraw(request.model));
            }
            if let Some(ratio) =
                entry.values("aspect_ratio").and_then(|r| aspect_ratio(request.shape, &r))
            {
                body["aspect_ratio"] = json!(ratio);
            }
            if entry.values("output_format").is_some_and(|f| f.contains(&"png")) {
                body["output_format"] = json!("png");
            }
        }

        let request = self.post(&self.slow_http, "/images")?.json(&body);
        let response: ImageResponse = read_json(send(request).await?).await?;
        let image = response
            .data
            .first()
            .ok_or_else(|| Error::Provider("the model returned no image".into()))?;
        let encoded = match image.b64_json.split_once(";base64,") {
            Some((_, encoded)) => encoded,
            None => &image.b64_json,
        };
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|error| Error::Provider(format!("unreadable image: {error}")))?;
        Ok(GeneratedImage { bytes, usage: response.usage.unwrap_or_default().into() })
    }
}

/// First supported ratio among those that suit the shape.
fn aspect_ratio<'a>(shape: ImageShape, supported: &[&'a str]) -> Option<&'a str> {
    let wanted: &[&str] = match shape {
        ImageShape::Portrait => &["2:3", "3:4", "4:5", "9:16"],
        ImageShape::Landscape => &["3:2", "4:3", "5:4", "16:9"],
        ImageShape::Square => &["1:1"],
    };
    wanted.iter().find_map(|ratio| supported.iter().find(|s| *s == ratio).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_closest_supported_ratio() {
        assert_eq!(aspect_ratio(ImageShape::Portrait, &["1:1", "3:4", "2:3"]), Some("2:3"));
        assert_eq!(aspect_ratio(ImageShape::Portrait, &["1:1", "9:16"]), Some("9:16"));
        assert_eq!(aspect_ratio(ImageShape::Landscape, &["1:1"]), None);
    }
}
