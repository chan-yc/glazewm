use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// A monitor preference or an ordered list of preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, try_from = "RawBinding")]
pub enum MonitorBinding {
  Single(MonitorSelector),
  List(Vec<MonitorSelector>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawBinding {
  Single(MonitorSelector),
  List(Vec<MonitorSelector>),
}

impl TryFrom<RawBinding> for MonitorBinding {
  type Error = String;

  /// Rejects empty preference lists.
  fn try_from(value: RawBinding) -> Result<Self, Self::Error> {
    match value {
      RawBinding::Single(selector) => Ok(Self::Single(selector)),
      RawBinding::List(selectors) if !selectors.is_empty() => {
        Ok(Self::List(selectors))
      }
      RawBinding::List(_) => {
        Err("Monitor binding list cannot be empty.".into())
      }
    }
  }
}

/// A zero-based index, system display role, or friendly-name regex.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "RawSelector", into = "RawSelector")]
pub enum MonitorSelector {
  Index(u32),
  Main,
  Secondary,
  Pattern(Regex),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum RawSelector {
  Index(u32),
  Name(String),
}

impl TryFrom<RawSelector> for MonitorSelector {
  type Error = regex::Error;

  /// Compiles friendly-name patterns once, during deserialization.
  fn try_from(value: RawSelector) -> Result<Self, Self::Error> {
    match value {
      RawSelector::Index(index) => Ok(Self::Index(index)),
      RawSelector::Name(name) => match name.as_str() {
        "main" => Ok(Self::Main),
        "secondary" => Ok(Self::Secondary),
        _ => RegexBuilder::new(&name)
          .case_insensitive(true)
          .build()
          .map(Self::Pattern),
      },
    }
  }
}

impl From<MonitorSelector> for RawSelector {
  /// Preserves the scalar representation used in configuration and IPC.
  fn from(value: MonitorSelector) -> Self {
    match value {
      MonitorSelector::Index(index) => Self::Index(index),
      MonitorSelector::Main => Self::Name("main".into()),
      MonitorSelector::Secondary => Self::Name("secondary".into()),
      MonitorSelector::Pattern(pattern) => {
        Self::Name(pattern.as_str().into())
      }
    }
  }
}

impl PartialEq for MonitorSelector {
  /// Compares selectors by their configuration representation.
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Index(left), Self::Index(right)) => left == right,
      (Self::Main, Self::Main) | (Self::Secondary, Self::Secondary) => {
        true
      }
      (Self::Pattern(left), Self::Pattern(right)) => {
        left.as_str() == right.as_str()
      }
      _ => false,
    }
  }
}

impl MonitorBinding {
  /// Resolves preferences against monitors ordered from left to right.
  ///
  /// Each tuple contains the friendly name and system-primary status.
  /// Returns `None` when no selector matches a connected monitor.
  #[must_use]
  pub fn resolve(&self, monitors: &[(&str, bool)]) -> Option<usize> {
    let selectors = match self {
      Self::Single(selector) => std::slice::from_ref(selector),
      Self::List(selectors) => selectors.as_slice(),
    };

    selectors.iter().find_map(|selector| match selector {
      MonitorSelector::Index(index) => usize::try_from(*index)
        .ok()
        .filter(|index| *index < monitors.len()),
      MonitorSelector::Main => {
        monitors.iter().position(|(_, primary)| *primary)
      }
      MonitorSelector::Secondary if monitors.len() == 2 => {
        monitors.iter().position(|(_, primary)| !primary)
      }
      MonitorSelector::Secondary => None,
      MonitorSelector::Pattern(pattern) => monitors
        .iter()
        .position(|(name, _)| !name.is_empty() && pattern.is_match(name)),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// Checks scalar compatibility, ordered matching, and topology changes.
  #[test]
  fn resolves_preferences() -> anyhow::Result<()> {
    let monitors = [
      ("Dell U2724D", false),
      ("Laptop Panel", true),
      ("LG", false),
    ];
    for (input, expected) in [
      ("0", Some(0)),
      ("3", None),
      (r#""main""#, Some(1)),
      (r#""secondary""#, None),
      (r#""dell.*""#, Some(0)),
      (r#""2724""#, Some(0)),
      (r#"["missing", "LG", 0]"#, Some(2)),
      (r#"["missing", 0, "LG"]"#, Some(0)),
      (r#""^Dell$""#, None),
    ] {
      let binding: MonitorBinding = serde_json::from_str(input)?;
      assert_eq!(binding.resolve(&monitors), expected, "{input}");
      assert_eq!(
        serde_json::from_str::<MonitorBinding>(&serde_json::to_string(
          &binding
        )?)?,
        binding
      );
    }
    let binding: MonitorBinding =
      serde_json::from_str(r#"["Dell", "LG", "main"]"#)?;
    assert_eq!(
      binding.resolve(&[("Laptop", true), ("LG", false)]),
      Some(1)
    );
    assert_eq!(binding.resolve(&[("Laptop", true)]), Some(0));
    assert_eq!(binding.resolve(&[]), None);
    let secondary: MonitorBinding =
      serde_json::from_str(r#""secondary""#)?;
    assert_eq!(
      secondary.resolve(&[("Laptop", true), ("Dell", false)]),
      Some(1)
    );
    assert_eq!(secondary.resolve(&[("Laptop", true)]), None);
    let pattern: MonitorBinding = serde_json::from_str(r#""Dell""#)?;
    assert_eq!(
      pattern.resolve(&[("Dell", false), ("Dell", true)]),
      Some(0)
    );
    Ok(())
  }

  /// Rejects malformed selectors and empty preference lists.
  #[test]
  fn rejects_invalid_bindings() {
    for input in ["[]", "-1", "1.5", "true", r#""[""#, "[[0]]"] {
      assert!(
        serde_json::from_str::<MonitorBinding>(input).is_err(),
        "{input}"
      );
    }
  }
}
