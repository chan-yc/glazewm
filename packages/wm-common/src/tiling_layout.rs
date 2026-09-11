use std::str::FromStr;

use anyhow::bail;
use serde::{Deserialize, Serialize};

/// Layout algorithm used by a directional tiling container.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TilingLayout {
  /// Places children beside one another along the container orientation.
  #[default]
  Tiles,
  /// Overlaps children while exposing adjacent children at the edges.
  Accordion,
}

impl FromStr for TilingLayout {
  type Err = anyhow::Error;

  /// Parses a string into a tiling layout.
  fn from_str(unparsed: &str) -> anyhow::Result<Self> {
    match unparsed {
      "tiles" => Ok(Self::Tiles),
      "accordion" => Ok(Self::Accordion),
      _ => bail!("Not a valid tiling layout: {}", unparsed),
    }
  }
}
