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
  /// `secondary` matches only when exactly two monitors are connected and
  /// one of them is primary. Monitors without a friendly name are skipped
  /// by pattern selectors. Returns `None` when no selector matches.
  #[must_use]
  pub fn resolve(
    &self,
    monitors: &[(Option<&str>, bool)],
  ) -> Option<usize> {
    let selectors = match self {
      Self::Single(selector) => std::slice::from_ref(selector),
      Self::List(selectors) => selectors.as_slice(),
    };

    for selector in selectors {
      let resolved = match selector {
        MonitorSelector::Index(index) => usize::try_from(*index)
          .ok()
          .filter(|index| *index < monitors.len()),
        MonitorSelector::Main => {
          monitors.iter().position(|(_, primary)| *primary)
        }
        MonitorSelector::Secondary
          if monitors.len() == 2
            && monitors.iter().any(|(_, primary)| *primary) =>
        {
          monitors.iter().position(|(_, primary)| !primary)
        }
        MonitorSelector::Secondary => None,
        MonitorSelector::Pattern(pattern) => {
          monitors.iter().position(|(name, _)| {
            // Skip unnamed displays (e.g. built-in panels on Windows) so
            // later monitors and fallback selectors are still evaluated.
            name.is_some_and(|name| {
              !name.is_empty() && pattern.is_match(name)
            })
          })
        }
      };
      if resolved.is_some() {
        return resolved;
      }
    }

    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn resolves_preferences() -> anyhow::Result<()> {
    let monitors = [
      (Some("Dell U2724D"), false),
      (Some("Laptop Panel"), true),
      (Some("LG"), false),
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
      binding.resolve(&[(Some("Laptop"), true), (Some("LG"), false)]),
      Some(1)
    );
    assert_eq!(binding.resolve(&[(Some("Laptop"), true)]), Some(0));
    assert_eq!(binding.resolve(&[]), None);
    let secondary: MonitorBinding =
      serde_json::from_str(r#""secondary""#)?;
    assert_eq!(
      secondary.resolve(&[(Some("Laptop"), true), (Some("Dell"), false)]),
      Some(1)
    );
    assert_eq!(secondary.resolve(&[(Some("Laptop"), true)]), None);
    assert_eq!(
      secondary.resolve(&[(Some("Left"), false), (Some("Right"), false)]),
      None
    );
    let pattern: MonitorBinding = serde_json::from_str(r#""Dell""#)?;
    assert_eq!(
      pattern.resolve(&[(Some("Dell"), false), (Some("Dell"), true)]),
      Some(0)
    );
    let fallback: MonitorBinding =
      serde_json::from_str(r#"["office", "main"]"#)?;
    assert_eq!(
      fallback.resolve(&[(None, false), (Some("Laptop"), true)]),
      Some(1)
    );
    assert_eq!(
      fallback.resolve(&[(Some("Other"), false), (Some("Laptop"), true)]),
      Some(1)
    );
    let dell: MonitorBinding = serde_json::from_str(r#""Dell""#)?;
    assert_eq!(
      dell.resolve(&[(None, false), (Some("Dell"), false)]),
      Some(1)
    );
    assert_eq!(
      dell.resolve(&[(Some("Dell"), false), (None, false)]),
      Some(0)
    );
    let office_or_home: MonitorBinding =
      serde_json::from_str(r#"["^DELL P2725D$", "secondary", "main"]"#)?;
    assert_eq!(
      office_or_home.resolve(&[
        (None, true),
        (Some("DELL P2725D"), false),
        (Some("DELL P2725D"), false),
      ]),
      Some(1)
    );
    assert_eq!(
      office_or_home.resolve(&[(None, true), (Some("Home LG"), false)]),
      Some(1)
    );
    Ok(())
  }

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
