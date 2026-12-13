use std::str::FromStr;

use anyhow::bail;
use serde::{Deserialize, Serialize};

use crate::TilingDirection;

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

/// A layout description used to select or cycle container layouts.
#[derive(Clone, Debug, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub enum LayoutDescription {
  Tiles,
  Accordion,
  Horizontal,
  Vertical,
  HTiles,
  VTiles,
  HAccordion,
  VAccordion,
}

impl LayoutDescription {
  /// Resolves a description, preserving unspecified layout properties.
  #[must_use]
  pub fn resolve(
    &self,
    layout: &TilingLayout,
    direction: &TilingDirection,
  ) -> (TilingLayout, TilingDirection) {
    match self {
      Self::Tiles => (TilingLayout::Tiles, direction.clone()),
      Self::Accordion => (TilingLayout::Accordion, direction.clone()),
      Self::Horizontal => (layout.clone(), TilingDirection::Horizontal),
      Self::Vertical => (layout.clone(), TilingDirection::Vertical),
      Self::HTiles => (TilingLayout::Tiles, TilingDirection::Horizontal),
      Self::VTiles => (TilingLayout::Tiles, TilingDirection::Vertical),
      Self::HAccordion => {
        (TilingLayout::Accordion, TilingDirection::Horizontal)
      }
      Self::VAccordion => {
        (TilingLayout::Accordion, TilingDirection::Vertical)
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::*;
  use crate::{AppCommand, InvokeCommand};

  /// Checks all combined layout spellings through the actual CLI parser.
  #[test]
  fn accordion_layout_command_parsing() -> anyhow::Result<()> {
    for description in [
      "h_accordion",
      "v_accordion",
      "h_tiles",
      "v_tiles",
      "horizontal",
      "vertical",
      "tiles",
      "accordion",
    ] {
      let parsed = AppCommand::try_parse_from([
        "glazewm",
        "command",
        "layout",
        "--root",
        description,
        "tiles",
      ])?;
      assert!(matches!(parsed, AppCommand::Command {
        command: InvokeCommand::Layout { root: true, layouts }, ..
      } if layouts.len() == 2));
    }
    assert!(AppCommand::try_parse_from(["glazewm", "command", "layout"])
      .is_err());
    assert!(AppCommand::try_parse_from([
      "glazewm", "command", "layout", "invalid"
    ])
    .is_err());
    Ok(())
  }

  /// Checks that partial descriptions preserve the other property.
  #[test]
  fn accordion_layout_description_resolution() {
    assert_eq!(
      LayoutDescription::Accordion
        .resolve(&TilingLayout::Tiles, &TilingDirection::Vertical),
      (TilingLayout::Accordion, TilingDirection::Vertical)
    );
    assert_eq!(
      LayoutDescription::Horizontal
        .resolve(&TilingLayout::Accordion, &TilingDirection::Vertical),
      (TilingLayout::Accordion, TilingDirection::Horizontal)
    );
    assert_eq!(
      LayoutDescription::VTiles
        .resolve(&TilingLayout::Accordion, &TilingDirection::Horizontal),
      (TilingLayout::Tiles, TilingDirection::Vertical)
    );
  }
}
