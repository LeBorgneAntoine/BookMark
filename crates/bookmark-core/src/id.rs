//! Typed identifiers.
//!
//! Identifiers end up in file names, so parsing accepts nothing but 32 lowercase
//! hexadecimal characters. That rules out path traversal by construction.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::Error;

macro_rules! id {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(uuid::Uuid::new_v4().simple().to_string())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(value: &str) -> Result<Self, Error> {
                let valid = value.len() == 32
                    && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                if valid {
                    Ok(Self(value.to_owned()))
                } else {
                    Err(Error::Invalid(concat!("malformed ", stringify!($name)).into()))
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = Error;

            fn try_from(value: String) -> Result<Self, Error> {
                value.parse()
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    )+};
}

id!(BookId, ChapterId, ContextId, ImageId, CheckpointId, RemarkId, DocumentId);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_round_trip() {
        let id = BookId::new();
        assert_eq!(id.as_str().parse::<BookId>().unwrap(), id);
    }

    #[test]
    fn rejects_anything_that_could_escape_a_folder() {
        for bad in ["", "..", "../../etc/passwd", "ABCDEF", &"g".repeat(32), &"a".repeat(33)] {
            assert!(bad.parse::<BookId>().is_err(), "{bad} should be rejected");
        }
    }
}
