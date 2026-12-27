//! User preferences. Every field has a default, so older files keep loading.

use serde::{Deserialize, Serialize};

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $first:ident $(, $other:ident)* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { #[default] $first $(, $other)* }
    };
}

choice!(Theme { Graphite, Midnight, Light, System });
choice!(Accent { Neutral, Blue, Green, Amber, Rose, Violet });
choice!(Paper { Ivory, White, Sepia, Slate });
choice!(
    /// How a book is read: on its pages, in one long column, or on two pages as large as the
    /// screen.
    Reader { Book, Scroll, Full }
);
choice!(Margins { Normal, Narrow, Wide });
choice!(ParagraphStyle { Indented, Spaced });
choice!(PageTurn { Curl, Flat, Instant });
choice!(TurnSpeed { Normal, Slow, Fast });

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub appearance: AppearanceSettings,
    pub book: BookSettings,
    pub ai: AiSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralSettings {
    /// Interface language tag, or `system`.
    pub language: String,
    /// Pre-filled author of new books.
    pub author_name: String,
    pub check_for_updates: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearanceSettings {
    pub theme: Theme,
    pub accent: Accent,
    /// Percentage.
    pub interface_scale: u32,
    pub reduce_motion: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BookSettings {
    /// Key of a font in the interface's font catalogue.
    pub font: String,
    pub font_size: u32,
    /// Percentage of the font size.
    pub line_height: u32,
    pub paper: Paper,
    /// Shows the grain and the fibres of the paper.
    pub paper_texture: bool,
    pub margins: Margins,
    pub paragraph_style: ParagraphStyle,
    pub justify: bool,
    pub hyphenate: bool,
    pub drop_caps: bool,
    pub page_turn: PageTurn,
    pub turn_speed: TurnSpeed,
    /// Turn pages automatically while an agent writes.
    pub follow_writing: bool,
    pub reader: Reader,
    /// Size of the text while it scrolls.
    pub scroll_size: u32,
    /// Size of the text on pages that fill the screen.
    pub full_size: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSettings {
    pub text_model: String,
    pub image_model: String,
    /// `None` leaves the choice to the model; some models reject the parameter.
    pub temperature: Option<f32>,
    pub max_output_tokens: u32,
    /// Upper bound on model calls in one run.
    pub max_steps: u32,
    /// Lets the AI look things up on the web.
    pub web_search: bool,
    /// Offers directions to choose from after each new chapter.
    pub offer_directions: bool,
    /// Has each new chapter read again, for remarks.
    pub second_reader: bool,
    /// Draws a portrait of every new character.
    pub portraits: bool,
    /// Has a chapter read to say why its characters are there, when the reader asks who is.
    pub cast_notes: bool,
    /// Empty to use the writer's.
    pub reader_model: String,
    /// Past conversation entries sent with each request.
    pub history_length: u32,
    /// Standing instructions added to every request.
    pub instructions: String,
    /// Art direction added to every image prompt.
    pub image_style: String,
    pub disabled_skills: Vec<String>,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { language: "system".into(), author_name: String::new(), check_for_updates: true }
    }
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            accent: Accent::default(),
            interface_scale: 100,
            reduce_motion: false,
        }
    }
}

impl Default for BookSettings {
    fn default() -> Self {
        Self {
            font: "literata".into(),
            font_size: 16,
            line_height: 155,
            paper: Paper::default(),
            paper_texture: true,
            margins: Margins::default(),
            paragraph_style: ParagraphStyle::default(),
            justify: true,
            hyphenate: true,
            drop_caps: true,
            page_turn: PageTurn::default(),
            turn_speed: TurnSpeed::default(),
            follow_writing: true,
            reader: Reader::default(),
            scroll_size: 24,
            full_size: 26,
        }
    }
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            text_model: "anthropic/claude-sonnet-5.6".into(),
            image_model: "google/gemini-3.1-flash-image".into(),
            temperature: None,
            max_output_tokens: 16_000,
            max_steps: 24,
            web_search: true,
            offer_directions: true,
            second_reader: false,
            portraits: true,
            cast_notes: true,
            reader_model: String::new(),
            history_length: 12,
            instructions: String::new(),
            image_style: String::new(),
            disabled_skills: Vec::new(),
        }
    }
}

impl AiSettings {
    /// The model that reads chapters again.
    pub fn reader(&self) -> &str {
        match self.reader_model.trim() {
            "" => &self.text_model,
            model => model,
        }
    }
}

impl Settings {
    /// Brings hand-edited or outdated values back into range.
    pub fn normalized(mut self) -> Self {
        self.appearance.interface_scale = self.appearance.interface_scale.clamp(80, 140);
        self.book.font_size = self.book.font_size.clamp(12, 26);
        self.book.scroll_size = self.book.scroll_size.clamp(16, 48);
        self.book.full_size = self.book.full_size.clamp(16, 60);
        self.book.line_height = self.book.line_height.clamp(120, 220);
        self.ai.temperature =
            self.ai.temperature.filter(|t| t.is_finite()).map(|t| t.clamp(0.0, 2.0));
        self.ai.max_output_tokens = self.ai.max_output_tokens.clamp(1_000, 128_000);
        self.ai.max_steps = self.ai.max_steps.clamp(2, 60);
        self.ai.history_length = self.ai.history_length.min(60);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"book":{"fontSize":20},"unknown":1}"#).unwrap();
        assert_eq!(settings.book.font_size, 20);
        assert_eq!(settings.book.font, "literata");
        assert!(settings.book.paper_texture);
        assert_eq!(settings.ai, AiSettings::default());
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let mut settings = Settings::default();
        settings.book.font_size = 900;
        settings.book.scroll_size = 0;
        settings.book.full_size = 99;
        settings.ai.temperature = Some(9.0);
        settings.ai.max_steps = 0;
        let settings = settings.normalized();
        assert_eq!(settings.book.font_size, 26);
        assert_eq!((settings.book.scroll_size, settings.book.full_size), (16, 60));
        assert_eq!(settings.ai.temperature, Some(2.0));
        assert_eq!(settings.ai.max_steps, 2);
    }
}
