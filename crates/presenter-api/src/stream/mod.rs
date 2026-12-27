//! The graphics over the video: outputs with their scenes and elements, the
//! presets they show, the names of guests, pictures, fonts and films.

pub mod files;
pub mod nameplates;
pub mod outputs;
pub mod presets;
pub mod scenes;

use serde::{Deserialize, Deserializer, Serialize};

/// All ids of a list, in their new order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub ids: Vec<i64>,
}

/// For a value that can be left as it is (`None`), taken away (`Some(None)`) or
/// set: with `default`, the field is asked only when it was sent.
fn sent<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}
