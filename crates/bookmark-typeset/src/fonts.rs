//! Fonts shipped with the application, all under the SIL Open Font License.

macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!("../../../assets/fonts/", $file)).as_slice()
    };
}

/// Files to register, for this crate and for the interface.
pub const FILES: [&[u8]; 11] = [
    font!("Literata.ttf"),
    font!("Literata-Italic.ttf"),
    font!("EBGaramond.ttf"),
    font!("EBGaramond-Italic.ttf"),
    font!("Lora.ttf"),
    font!("Lora-Italic.ttf"),
    font!("CrimsonPro.ttf"),
    font!("CrimsonPro-Italic.ttf"),
    font!("Atkinson-Regular.ttf"),
    font!("Atkinson-Italic.ttf"),
    font!("Atkinson-Bold.ttf"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BookFont {
    /// Stored in the settings.
    pub key: &'static str,
    pub family: &'static str,
}

impl BookFont {
    pub const ALL: [Self; 5] = [
        Self { key: "literata", family: "Literata" },
        Self { key: "garamond", family: "EB Garamond" },
        Self { key: "lora", family: "Lora" },
        Self { key: "crimson", family: "Crimson Pro" },
        Self { key: "atkinson", family: "Atkinson Hyperlegible" },
    ];

    /// Falls back to the first font, so an unknown key never prevents reading.
    pub fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|font| font.key == key).unwrap_or(Self::ALL[0])
    }
}
