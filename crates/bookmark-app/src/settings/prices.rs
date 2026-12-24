//! Prices in words.

use bookmark_core::ai::Price;
use gpui::SharedString;

use crate::{i18n::dollars, tr};

/// A price in the columns of a list: read then written, or per picture.
pub fn columns(price: Price) -> Vec<SharedString> {
    match price {
        Price::Tokens { input: 0.0, output: 0.0, .. } => vec![tr!("ai.free")],
        Price::Tokens { input, output, .. } => {
            vec![dollars(input).into(), dollars(output).into()]
        }
        Price::Picture { from, .. } => vec![tr!("ai.each_picture", price = dollars(from))],
        Price::PictureTokens(price) => vec![tr!("ai.each_million", price = dollars(price))],
        Price::Unknown => vec!["—".into()],
    }
}

pub fn sentence(price: Price) -> SharedString {
    match price {
        Price::Tokens { input: 0.0, output: 0.0, .. } => tr!("ai.free_hint"),
        Price::Tokens { input, output, cached: Some(cached) } => tr!(
            "ai.price_cached",
            input = dollars(input),
            output = dollars(output),
            cached = dollars(cached)
        ),
        Price::Tokens { input, output, cached: None } => {
            tr!("ai.price", input = dollars(input), output = dollars(output))
        }
        Price::Picture { from, more: false } => tr!("ai.price_picture", price = dollars(from)),
        Price::Picture { from, more: true } => tr!("ai.price_picture_from", price = dollars(from)),
        Price::PictureTokens(price) => tr!("ai.price_picture_tokens", price = dollars(price)),
        Price::Unknown => tr!("ai.variable_price"),
    }
}
