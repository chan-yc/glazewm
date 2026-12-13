use std::{iter, path::PathBuf};

use clap::{error::KindFormatter, Args, Parser, ValueEnum};
use serde::{Deserialize, Deserializer, Serialize};
use tracing::Level;
use uuid::Uuid;
use wm_platform::{Delta, Direction, LengthValue, OpacityValue};

use crate::{LayoutDescription, TilingDirection, TilingLayout};

const VERSION: &str = env!("VERSION_NUMBER");

#[derive(Clone, Debug, Parser)]
#[clap(name = "glazewm", author, version = VERSION, about, long_about = None)]
pub enum AppCommand {
  /// Starts the window manager.
  Start {
    /// Custom path to user config file.
    ///
    /// The default path is `%userprofile%/.glzr/glazewm/config.yaml`
    #[clap(short = 'c', long = "config", value_hint = clap::ValueHint::FilePath)]
    config_path: Option<PathBuf>,

    #[clap(flatten)]
    verbosity: Verbosity,
  },

  /// Retrieves and outputs a specific part of the window manager's state.
  ///
  /// Requires an already running instance of the window manager.
  #[clap(alias = "q")]
  Query {
    #[clap(subcommand)]
    command: QueryCommand,
  },

  /// Lists monitors with readable names and workspace binding selectors.
  ///
  /// Requires an already running instance of the window manager.
  ListMonitors,

  /// Invokes a window manager command.
  ///
  /// Requires an already running instance of the window manager.
  #[clap(alias = "c")]
  Command {
    #[clap(long = "id")]
    subject_container_id: Option<Uuid>,

    #[clap(subcommand)]
    command: InvokeCommand,
  },

  /// Subscribes to one or more WM events (e.g. `window_close`), and
  /// continuously outputs the incoming events.
  ///
  /// Requires an already running instance of the window manager.
  Sub {
    /// WM event(s) to subscribe to.
    #[clap(short = 'e', long, value_enum, num_args = 1..)]
    events: Vec<SubscribableEvent>,
  },

  /// Unsubscribes from a prior event subscription.
  ///
  /// Requires an already running instance of the window manager.
  Unsub {
    /// Subscription ID to unsubscribe from.
    #[clap(long = "id")]
    subscription_id: Uuid,
  },
}

impl AppCommand {
  /// Parses `AppCommand` from command line arguments.
  ///
  /// Defaults to `AppCommand::Start` if no arguments are provided.
  #[must_use]
  pub fn parse_with_default(args: &Vec<String>) -> Self {
    if args.len() == 1 {
      AppCommand::Start {
        config_path: None,
        verbosity: Verbosity {
          verbose: false,
          quiet: false,
        },
      }
    } else {
      AppCommand::parse_from(args)
    }
  }
}

/// Verbosity flags to be used with `#[command(flatten)]`.
#[derive(Args, Clone, Debug)]
#[clap(about = None, long_about = None)]
pub struct Verbosity {
  /// Enables verbose logging.
  #[clap(short = 'v', long, action)]
  verbose: bool,

  /// Disables logging.
  #[clap(short = 'q', long, action, conflicts_with = "verbose")]
  quiet: bool,
}

impl Verbosity {
  /// Gets the log level based on the verbosity flags.
  #[must_use]
  pub fn level(&self) -> Level {
    match (self.verbose, self.quiet) {
      (true, _) => Level::DEBUG,
      (_, true) => Level::ERROR,
      _ => Level::INFO,
    }
  }
}

#[derive(Clone, Debug, Parser)]
pub enum QueryCommand {
  /// Outputs metadata about the application (e.g. version number).
  AppMetadata,
  /// Outputs the active binding modes.
  BindingModes,
  /// Outputs the focused container (either a window or an empty
  /// workspace).
  Focused,
  /// Outputs the tiling direction of the focused container.
  TilingDirection,
  /// Outputs all monitors.
  Monitors,
  /// Outputs all windows.
  Windows,
  /// Outputs all active workspaces.
  Workspaces,
  /// Outputs whether the window manager is paused.
  Paused,
}

#[derive(Clone, Debug, PartialEq, ValueEnum)]
#[clap(rename_all = "snake_case")]
pub enum SubscribableEvent {
  All,
  ApplicationExiting,
  BindingModesChanged,
  FocusChanged,
  FocusedContainerMoved,
  MonitorAdded,
  MonitorUpdated,
  MonitorRemoved,
  TilingDirectionChanged,
  TilingLayoutChanged,
  UserConfigChanged,
  WindowManaged,
  WindowUnmanaged,
  WorkspaceActivated,
  WorkspaceDeactivated,
  WorkspaceUpdated,
  PauseChanged,
}

#[derive(Clone, Debug, Parser, PartialEq, Serialize)]
pub enum InvokeCommand {
  AdjustBorders(InvokeAdjustBordersCommand),
  Close,
  Focus(InvokeFocusCommand),
  Ignore,
  Move(InvokeMoveCommand),
  MoveWorkspace {
    #[clap(long)]
    direction: Direction,
  },
  Position(InvokePositionCommand),
  Resize(InvokeResizeCommand),
  UpdateWorkspaceConfig {
    #[clap(long, allow_hyphen_values = true)]
    workspace: Option<String>,
    #[clap(flatten)]
    new_config: InvokeUpdateWorkspaceConfig,
  },
  SetFloating {
    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    shown_on_top: Option<bool>,

    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    centered: Option<bool>,

    #[clap(long, allow_hyphen_values = true)]
    x_pos: Option<i32>,

    #[clap(long, allow_hyphen_values = true)]
    y_pos: Option<i32>,

    #[clap(long, allow_hyphen_values = true)]
    width: Option<LengthValue>,

    #[clap(long, allow_hyphen_values = true)]
    height: Option<LengthValue>,
  },
  SetFullscreen {
    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    shown_on_top: Option<bool>,

    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    maximized: Option<bool>,
  },
  SetMinimized,
  SetTiling,
  SetTitleBarVisibility {
    #[clap(required = true, value_enum)]
    visibility: TitleBarVisibility,
  },
  SetTransparency(SetTransparencyCommand),
  ShellExec {
    #[clap(long, action)]
    hide_window: bool,

    #[clap(required = true, trailing_var_arg = true)]
    command: Vec<String>,
  },
  // Reuse `InvokeResizeCommand` struct.
  Size(InvokeResizeCommand),
  ToggleFloating {
    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    shown_on_top: Option<bool>,

    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    centered: Option<bool>,
  },
  ToggleFullscreen {
    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    shown_on_top: Option<bool>,

    #[clap(long, default_missing_value = "true", require_equals = true, num_args = 0..=1)]
    maximized: Option<bool>,
  },
  ToggleMinimized,
  ToggleTiling,
  ToggleTilingDirection,
  ToggleTilingLayout,
  JoinWith {
    #[clap(required = true)]
    direction: Direction,
  },
  Layout {
    #[clap(long)]
    root: bool,
    #[clap(required = true, num_args = 1.., value_enum)]
    layouts: Vec<LayoutDescription>,
  },
  SetTilingDirection {
    #[clap(required = true)]
    tiling_direction: TilingDirection,
  },
  SetTilingLayout {
    #[clap(required = true)]
    tiling_layout: TilingLayout,
  },
  WmCycleFocus {
    #[clap(long, default_value_t = false)]
    omit_floating: bool,

    #[clap(long, default_value_t = false)]
    omit_fullscreen: bool,

    #[clap(long, default_value_t = true)]
    omit_minimized: bool,

    #[clap(long, default_value_t = false)]
    omit_tiling: bool,
  },
  WmDisableBindingMode {
    #[clap(long)]
    name: String,
  },
  WmEnableBindingMode {
    #[clap(long)]
    name: String,
  },
  WmExit,
  WmRedraw,
  WmReloadConfig,
  WmTogglePause,
}

/// Splits a command into arguments, keeping quoted text together.
///
/// A backslash outside quotes is literal, so Windows paths stay intact.
/// Inside double quotes, a backslash escapes only `"` and `\`. Single
/// quotes are literal. Returns an error when a quote is not closed.
pub fn split_command_line(input: &str) -> anyhow::Result<Vec<String>> {
  let mut args = Vec::new();
  let mut current = String::new();
  let mut chars = input.chars();
  let mut in_token = false;
  let mut quote: Option<Quote> = None;

  while let Some(ch) = chars.next() {
    match quote {
      Some(Quote::Single) => {
        if ch == '\'' {
          quote = None;
        } else {
          current.push(ch);
        }
        in_token = true;
      }
      Some(Quote::Double) => {
        if ch == '\\' {
          match chars.next() {
            Some(escaped @ ('"' | '\\')) => current.push(escaped),
            Some(next) => {
              current.push('\\');
              current.push(next);
            }
            None => current.push('\\'),
          }
        } else if ch == '"' {
          quote = None;
        } else {
          current.push(ch);
        }
        in_token = true;
      }
      None => {
        if ch.is_whitespace() {
          if in_token {
            args.push(std::mem::take(&mut current));
            in_token = false;
          }
        } else if ch == '"' {
          quote = Some(Quote::Double);
          in_token = true;
        } else if ch == '\'' {
          quote = Some(Quote::Single);
          in_token = true;
        } else {
          current.push(ch);
          in_token = true;
        }
      }
    }
  }

  if quote.is_some() {
    anyhow::bail!("Unclosed quote in command.");
  }
  if in_token {
    args.push(current);
  }
  Ok(args)
}

/// The quote that is currently open while splitting a command.
enum Quote {
  Single,
  Double,
}

/// Joins arguments so [`split_command_line`] returns the same list.
///
/// Arguments that contain whitespace or quotes are wrapped in double
/// quotes. Backslashes and quotes inside that wrapping are escaped.
#[must_use]
pub fn join_command_line(args: &[String]) -> String {
  args
    .iter()
    .map(|arg| {
      if arg.is_empty()
        || arg.contains(char::is_whitespace)
        || arg.contains(['"', '\''])
      {
        let mut quoted = String::from("\"");
        for ch in arg.chars() {
          if ch == '\\' || ch == '"' {
            quoted.push('\\');
          }
          quoted.push(ch);
        }
        quoted.push('"');
        quoted
      } else {
        arg.clone()
      }
    })
    .collect::<Vec<_>>()
    .join(" ")
}

impl<'de> Deserialize<'de> for InvokeCommand {
  fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
  where
    D: Deserializer<'de>,
  {
    // Clap expects an array of string slices where the first argument is
    // the binary name/path. When deserializing commands from the user
    // config, we therefore have to prepend an additional empty argument.
    let unparsed = String::deserialize(deserializer)?;
    let unparsed_split = iter::once(String::new()).chain(
      split_command_line(&unparsed).map_err(serde::de::Error::custom)?,
    );

    InvokeCommand::try_parse_from(unparsed_split).map_err(|err| {
      // Format the error message and remove the "error: " prefix.
      let err_msg = err.apply::<KindFormatter>().to_string();
      serde::de::Error::custom(err_msg.trim_start_matches("error: "))
    })
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, ValueEnum)]
#[clap(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TitleBarVisibility {
  Shown,
  Hidden,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = true)]
pub struct InvokeAdjustBordersCommand {
  #[clap(long, allow_hyphen_values = true)]
  pub top: Option<LengthValue>,

  #[clap(long, allow_hyphen_values = true)]
  pub right: Option<LengthValue>,

  #[clap(long, allow_hyphen_values = true)]
  pub bottom: Option<LengthValue>,

  #[clap(long, allow_hyphen_values = true)]
  pub left: Option<LengthValue>,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(skip)]
#[command(group(clap::ArgGroup::new("focus_target").required(true).multiple(false).args(["direction", "container_id", "workspace_in_direction", "workspace", "monitor", "next_active_workspace", "prev_active_workspace", "next_workspace", "prev_workspace", "next_active_workspace_on_monitor", "prev_active_workspace_on_monitor", "recent_workspace"])))]
#[allow(clippy::struct_excessive_bools)]
pub struct InvokeFocusCommand {
  /// Wrap tiled focus within the workspace instead of crossing monitors.
  #[clap(long, requires = "direction", conflicts_with_all = ["container_id", "workspace_in_direction", "workspace", "monitor", "next_active_workspace", "prev_active_workspace", "next_workspace", "prev_workspace", "next_active_workspace_on_monitor", "prev_active_workspace_on_monitor", "recent_workspace"])]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub wrap_around_workspace: bool,

  #[clap(long)]
  pub direction: Option<Direction>,

  #[clap(long)]
  pub container_id: Option<Uuid>,

  #[clap(long)]
  pub workspace_in_direction: Option<Direction>,

  #[clap(long)]
  pub workspace: Option<String>,

  #[clap(long)]
  pub monitor: Option<usize>,

  #[clap(long)]
  pub next_active_workspace: bool,

  #[clap(long)]
  pub prev_active_workspace: bool,

  #[clap(long)]
  pub next_workspace: bool,

  #[clap(long)]
  pub prev_workspace: bool,

  #[clap(long)]
  pub next_active_workspace_on_monitor: bool,

  #[clap(long)]
  pub prev_active_workspace_on_monitor: bool,

  #[clap(long)]
  pub recent_workspace: bool,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = false)]
#[allow(clippy::struct_excessive_bools)]
pub struct InvokeMoveCommand {
  /// Direction to move the window.
  #[clap(long)]
  pub direction: Option<Direction>,

  /// Move window to workspace in specified direction.
  #[clap(long)]
  pub workspace_in_direction: Option<Direction>,

  /// Name of workspace to move the window.
  #[clap(long)]
  pub workspace: Option<String>,

  #[clap(long)]
  pub next_active_workspace: bool,

  #[clap(long)]
  pub prev_active_workspace: bool,

  #[clap(long)]
  pub next_workspace: bool,

  #[clap(long)]
  pub prev_workspace: bool,

  #[clap(long)]
  pub next_active_workspace_on_monitor: bool,

  #[clap(long)]
  pub prev_active_workspace_on_monitor: bool,

  #[clap(long)]
  pub recent_workspace: bool,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = true)]
pub struct InvokeResizeCommand {
  #[clap(long, allow_hyphen_values = true)]
  pub width: Option<LengthValue>,

  #[clap(long, allow_hyphen_values = true)]
  pub height: Option<LengthValue>,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = true)]
pub struct SetTransparencyCommand {
  #[clap(long)]
  pub opacity: Option<OpacityValue>,

  #[clap(long, allow_hyphen_values = true)]
  pub opacity_delta: Option<Delta<OpacityValue>>,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = true)]
pub struct InvokePositionCommand {
  #[clap(long, action)]
  pub centered: bool,

  #[clap(long, allow_hyphen_values = true)]
  pub x_pos: Option<i32>,

  #[clap(long, allow_hyphen_values = true)]
  pub y_pos: Option<i32>,
}

#[derive(Args, Clone, Debug, PartialEq, Serialize)]
#[group(required = true, multiple = true)]
pub struct InvokeUpdateWorkspaceConfig {
  #[clap(long, allow_hyphen_values = true)]
  pub name: Option<String>,

  #[clap(long, allow_hyphen_values = true)]
  pub display_name: Option<String>,

  /// YAML monitor selector: `0`, `main`, `secondary`, or `[office,
  /// main]`.
  #[clap(long)]
  pub bind_to_monitor: Option<String>,

  #[clap(long)]
  pub keep_alive: Option<bool>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn quoted_binding_reaches_the_parser() -> anyhow::Result<()> {
    for command in [
      "update-workspace-config --bind-to-monitor \"[office, main]\"",
      "update-workspace-config --bind-to-monitor '[office, main]'",
    ] {
      let parsed = InvokeCommand::try_parse_from(
        iter::once(String::new()).chain(split_command_line(command)?),
      )?;
      match parsed {
        InvokeCommand::UpdateWorkspaceConfig { new_config, .. } => {
          assert_eq!(
            new_config.bind_to_monitor.as_deref(),
            Some("[office, main]")
          );
        }
        other => panic!("unexpected command: {other:?}"),
      }
    }

    let from_config: InvokeCommand =
      serde_json::from_value(serde_json::json!(
        "update-workspace-config --bind-to-monitor \"[office, main]\""
      ))?;
    match from_config {
      InvokeCommand::UpdateWorkspaceConfig { new_config, .. } => {
        assert_eq!(
          new_config.bind_to_monitor.as_deref(),
          Some("[office, main]")
        );
      }
      other => panic!("unexpected command: {other:?}"),
    }

    assert_eq!(
      split_command_line(r"shell-exec C:\Windows\notepad.exe")?,
      vec![
        "shell-exec".to_string(),
        r"C:\Windows\notepad.exe".to_string()
      ]
    );
    assert_eq!(
      split_command_line(r#""C:\Program Files\Git\git-bash.exe""#)?,
      vec![r"C:\Program Files\Git\git-bash.exe".to_string()]
    );
    let argv = vec![
      "update-workspace-config".to_string(),
      "--bind-to-monitor".to_string(),
      "[office, main]".to_string(),
    ];
    assert_eq!(split_command_line(&join_command_line(&argv))?, argv);
    let path = vec![r"C:\Program Files\Git\git-bash.exe".to_string()];
    assert_eq!(split_command_line(&join_command_line(&path))?, path);
    assert!(split_command_line("focus --direction \"left").is_err());
    let focus = InvokeCommand::try_parse_from(
      iter::once(String::new())
        .chain(split_command_line("focus --direction left")?),
    )?;
    assert_eq!(
      focus,
      InvokeCommand::Focus(InvokeFocusCommand {
        direction: Some(wm_platform::Direction::Left),
        wrap_around_workspace: false,
        container_id: None,
        workspace_in_direction: None,
        workspace: None,
        monitor: None,
        next_active_workspace: false,
        prev_active_workspace: false,
        next_workspace: false,
        prev_workspace: false,
        next_active_workspace_on_monitor: false,
        prev_active_workspace_on_monitor: false,
        recent_workspace: false,
      })
    );
    Ok(())
  }
}

#[cfg(test)]
mod focus_tests {
  use super::*;

  /// Keeps legacy targets exclusive while allowing directional modifiers.
  #[test]
  fn focus_options_preserve_legacy_parsing() {
    for arguments in [
      vec!["--direction", "left"],
      vec!["--workspace", "Z"],
      vec!["--next-workspace"],
      vec!["--direction", "right", "--wrap-around-workspace"],
    ] {
      let parsed = AppCommand::try_parse_from(
        ["glazewm", "command", "focus"].into_iter().chain(arguments),
      );
      assert!(parsed.is_ok(), "{parsed:?}");
    }
    for arguments in [
      vec!["--wrap-around-workspace"],
      vec!["--workspace", "Z", "--wrap-around-workspace"],
      vec!["--direction", "left", "--workspace", "Z"],
      vec![],
    ] {
      let parsed = AppCommand::try_parse_from(
        ["glazewm", "command", "focus"]
          .into_iter()
          .chain(arguments.iter().copied()),
      );
      assert!(parsed.is_err(), "Accepted {arguments:?}: {parsed:?}");
    }
  }
}
