use crate::{Error, Result};

/// Image formats BookMark stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    /// Identifies a format from the file's own bytes; declared types are not trusted.
    pub fn sniff(bytes: &[u8]) -> Result<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => Ok(Self::Png),
            [0xFF, 0xD8, 0xFF, ..] => Ok(Self::Jpeg),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Ok(Self::Webp),
            _ => Err(Error::Invalid("unsupported image format".into())),
        }
    }

    pub fn from_media_type(media_type: &str) -> Result<Self> {
        match media_type {
            "image/png" => Ok(Self::Png),
            "image/jpeg" => Ok(Self::Jpeg),
            "image/webp" => Ok(Self::Webp),
            _ => Err(Error::Invalid("unsupported image format".into())),
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_known_formats_only() {
        assert_eq!(ImageFormat::sniff(b"\x89PNG\r\n").unwrap(), ImageFormat::Png);
        assert_eq!(ImageFormat::sniff(b"\xFF\xD8\xFF\xE0").unwrap(), ImageFormat::Jpeg);
        assert_eq!(ImageFormat::sniff(b"RIFF1234WEBPVP8").unwrap(), ImageFormat::Webp);
        assert!(ImageFormat::sniff(b"<svg onload=alert(1)>").is_err());
    }
}
