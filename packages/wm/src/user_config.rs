use std::{collections::HashMap, env, fs, path::PathBuf};

use anyhow::{Context, Result};
use wm_common::{
  InvokeCommand, KeybindingConfig, MatchType, ParsedConfig,
  WindowMatchConfig, WindowRuleConfig, WindowRuleEvent, WorkspaceConfig,
};

use crate::{
  models::{Monitor, WindowContainer, Workspace},
  traits::{CommonGetters, WindowGetters},
};

/// Resource string for the sample config file.
const SAMPLE_CONFIG: &str =
  include_str!("../../../resources/assets/sample-config.yaml");

#[derive(Debug)]
pub struct UserConfig {
  /// Path to the user config file.
  pub path: PathBuf,

  /// Parsed user config value.
  pub value: ParsedConfig,

  /// Unparsed user config string.
  pub value_str: String,

  /// Hashmap of window rule event types (e.g. `WindowRuleEvent::Manage`)
  /// and the corresponding window rules of that type.
  window_rules_by_event: HashMap<WindowRuleEvent, Vec<WindowRuleConfig>>,
}

impl UserConfig {
  /// Creates an instance of `UserConfig`. Reads and validates the user
  /// config from the given path.
  ///
  /// Creates a new config file from sample if it doesn't exist.
  pub fn new(config_path: Option<PathBuf>) -> anyhow::Result<Self> {
    let default_config_path = home::home_dir()
      .context("Unable to get home directory.")?
      .join(".glzr/glazewm/config.yaml");

    let config_path = config_path
      .or_else(|| env::var("GLAZEWM_CONFIG_PATH").ok().map(PathBuf::from))
      .unwrap_or(default_config_path);

    let (config_value, config_str) = Self::read(&config_path)?;

    let window_rules_by_event = Self::window_rules_by_event(&config_value);

    Ok(Self {
      path: config_path,
      value: config_value,
      value_str: config_str,
      window_rules_by_event,
    })
  }

  /// Creates a config from an already parsed value.
  ///
  /// Used by unit tests that do not read a config file.
  #[cfg(test)]
  pub fn from_value(value: ParsedConfig) -> Self {
    let window_rules_by_event = Self::window_rules_by_event(&value);
    Self {
      path: PathBuf::new(),
      value_str: String::new(),
      value,
      window_rules_by_event,
    }
  }

  /// Reads and validates the user config from the given path.
  ///
  /// Creates a new config file from sample if it doesn't exist.
  fn read(
    config_path: &PathBuf,
  ) -> anyhow::Result<(ParsedConfig, String)> {
    if !config_path.exists() {
      Self::create_sample(config_path)?;
    }

    let config_str = fs::read_to_string(config_path)
      .context("Unable to read config file.")?;

    // TODO: Improve error formatting of serde_yaml errors. Something
    // similar to https://github.com/AlexanderThaller/format_serde_error
    let config_value = serde_yaml::from_str(&config_str)?;

    Ok((config_value, config_str))
  }

  /// Initializes a new config file from the sample config resource.
  fn create_sample(config_path: &PathBuf) -> Result<()> {
    let parent_dir =
      config_path.parent().context("Invalid config path.")?;

    fs::create_dir_all(parent_dir).with_context(|| {
      format!("Unable to create directory {}.", config_path.display())
    })?;

    fs::write(config_path, SAMPLE_CONFIG).with_context(|| {
      format!("Unable to write to {}.", config_path.display())
    })?;

    Ok(())
  }

  pub fn reload(&mut self) -> anyhow::Result<()> {
    let (config_value, config_str) = Self::read(&self.path)?;

    self.window_rules_by_event =
      Self::window_rules_by_event(&config_value);
    self.value = config_value;
    self.value_str = config_str;

    Ok(())
  }

  fn default_window_rules(
    config_value: &ParsedConfig,
  ) -> Vec<WindowRuleConfig> {
    let mut window_rules = Vec::new();

    let floating_defaults =
      &config_value.window_behavior.state_defaults.floating;

    // Default float rules.
    window_rules.push(WindowRuleConfig {
      commands: vec![InvokeCommand::SetFloating {
        centered: Some(floating_defaults.centered),
        shown_on_top: Some(floating_defaults.shown_on_top),
        x_pos: None,
        y_pos: None,
        width: None,
        height: None,
      }],
      match_window: vec![
        WindowMatchConfig {
          window_class: Some(MatchType::Equals { equals:
          // W10/W11 system dialog shown when moving and deleting files.
          "OperationStatusWindow".to_string(),
        }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_class: Some(MatchType::Equals { equals:
          // W10/W11 system dialogs (e.g. File Explorer save/open dialog).
          "#32770".to_string(),
        }),
          ..WindowMatchConfig::default()
        },
      ],
      on: vec![WindowRuleEvent::Manage],
      run_once: true,
    });

    // Default ignore rules.
    window_rules.push(WindowRuleConfig {
      commands: vec![InvokeCommand::Ignore],
      match_window: vec![
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "SearchApp".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "SearchHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "ShellExperienceHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W10/11 start menu.
            equals: "StartMenuExperienceHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W10/11 screen snipping tool.
            equals: "ScreenClippingHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W11 lock screen.
            equals: "LockApp".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
      ],
      on: vec![WindowRuleEvent::Manage],
      run_once: true,
    });

    window_rules
  }

  fn window_rules_by_event(
    config_value: &ParsedConfig,
  ) -> HashMap<WindowRuleEvent, Vec<WindowRuleConfig>> {
    let mut window_rules_by_event = HashMap::new();

    // Combine user-defined window rules with the default ones.
    let default_window_rules = Self::default_window_rules(config_value);
    let all_window_rules = config_value
      .window_rules
      .iter()
      .chain(default_window_rules.iter());

    for window_rule in all_window_rules {
      for event_type in &window_rule.on {
        window_rules_by_event
          .entry(event_type.clone())
          .or_insert_with(Vec::new)
          .push(window_rule.clone());
      }
    }

    window_rules_by_event
  }

  /// Window rules that should be applied to the window when the given
  /// event occurs.
  pub fn pending_window_rules(
    &self,
    window: &WindowContainer,
    event: &WindowRuleEvent,
  ) -> Vec<WindowRuleConfig> {
    let window_title = window.native_properties().title;
    #[cfg(target_os = "windows")]
    let window_class = window.native_properties().class_name;
    let window_process = window.native_properties().process_name;

    let pending_window_rules = self
      .window_rules_by_event
      .get(event)
      .unwrap_or(&Vec::new())
      .iter()
      .filter(|rule| {
        // Skip if window has already ran the rule.
        if window.done_window_rules().contains(rule) {
          return false;
        }

        // Check if the window matches the rule.
        rule.match_window.iter().any(|match_config| {
          let is_process_match = match_config
            .window_process
            .as_ref()
            .is_none_or(|match_type| {
              // TODO: Temp fix for matching Zebar on both platforms with
              // the same process name. Consider using lowercase for every
              // `equals` match type.
              if window_process == "Zebar" {
                match_type.is_match("Zebar")
                  || match_type.is_match("zebar")
              } else {
                match_type.is_match(&window_process)
              }
            });

          let is_class_match = {
            #[cfg(target_os = "windows")]
            {
              match_config.window_class.as_ref().is_none_or(|match_type| {
                match_type.is_match(&window_class)
              })
            }
            #[cfg(not(target_os = "windows"))]
            {
              match_config.window_class.is_none()
            }
          };

          let is_title_match = match_config
            .window_title
            .as_ref()
            .is_none_or(|match_type| match_type.is_match(&window_title));

          is_process_match && is_class_match && is_title_match
        })
      })
      .cloned()
      .collect::<Vec<_>>();

    pending_window_rules
  }

  pub fn inactive_workspace_configs(
    &self,
    active_workspaces: &[Workspace],
  ) -> Vec<&WorkspaceConfig> {
    self
      .value
      .workspaces
      .iter()
      .filter(|config| {
        !active_workspaces
          .iter()
          .any(|workspace| workspace.config().name == config.name)
      })
      .collect()
  }

  pub fn workspace_config_for_monitor(
    &self,
    monitor: &Monitor,
    active_workspaces: &[Workspace],
    monitors: &[Monitor],
  ) -> Option<&WorkspaceConfig> {
    let inactive_configs =
      self.inactive_workspace_configs(active_workspaces);

    inactive_configs.into_iter().find(|&config| {
      config
        .bind_to_monitor
        .as_ref()
        .and_then(|binding| Monitor::resolve_binding(binding, monitors))
        .is_some_and(|target| target.id() == monitor.id())
    })
  }

  /// Gets the first inactive workspace config, prioritizing configs that
  /// don't have a monitor binding.
  pub fn next_inactive_workspace_config(
    &self,
    active_workspaces: &[Workspace],
  ) -> Option<&WorkspaceConfig> {
    let inactive_configs =
      self.inactive_workspace_configs(active_workspaces);

    inactive_configs
      .iter()
      .find(|config| config.bind_to_monitor.is_none())
      .or(inactive_configs.first())
      .copied()
  }

  pub fn workspace_config_index(
    &self,
    workspace_name: &str,
  ) -> Option<usize> {
    self
      .value
      .workspaces
      .iter()
      .position(|config| config.name == workspace_name)
  }

  pub fn sort_workspaces(&self, workspaces: &mut [Workspace]) {
    workspaces.sort_by_key(|workspace| {
      self.workspace_config_index(&workspace.config().name)
    });
  }

  /// Keybinding configs that should be active for the current binding mode
  /// and pause state.
  ///
  /// When paused, only the configs with `InvokeCommand::WmTogglePause` are
  /// returned so that unpausing remains possible.
  pub fn active_keybinding_configs(
    &self,
    binding_modes: &[wm_common::BindingModeConfig],
    is_paused: bool,
  ) -> impl Iterator<Item = KeybindingConfig> {
    let source_configs = if let Some(first_mode) = binding_modes.first() {
      &first_mode.keybindings
    } else {
      &self.value.keybindings
    }
    .clone();

    source_configs.into_iter().filter(move |kb| {
      if is_paused {
        kb.commands
          .contains(&wm_common::InvokeCommand::WmTogglePause)
      } else {
        true
      }
    })
  }
}

#[cfg(test)]
mod tests {
  use wm_platform::Rect;

  use super::*;
  use crate::{
    commands::{
      container::attach_container,
      monitor::{
        move_workspace_to_monitor, reconcile_workspace_bindings,
        sort_monitors,
      },
      workspace::activate_workspace,
    },
    models::NativeMonitorProperties,
    test_utils::mock_wm_state,
  };

  #[test]
  #[allow(clippy::too_many_lines)]
  fn monitor_bindings_follow_preferences() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let mut config = UserConfig {
      path: PathBuf::new(),
      value: serde_yaml::from_str(SAMPLE_CONFIG)?,
      value_str: String::new(),
      window_rules_by_event: HashMap::new(),
    };
    config.value.workspaces = serde_yaml::from_str(
      "- name: laptop\n  bind_to_monitor: main\n  keep_alive: true\n\
       - name: external\n  bind_to_monitor: [office, home, main]\n  keep_alive: true\n\
       - name: spare\n\
       - name: spare2\n\
       - name: spare3\n\
       - name: inactive\n  bind_to_monitor: [office, home, main]\n",
    )?;
    let laptop = Monitor::mock().call();
    laptop.set_native_properties(
      NativeMonitorProperties::mock()
        .friendly_name("Laptop".into())
        .is_primary(true)
        .call(),
    );
    let external = Monitor::mock().call();
    external.set_native_properties(
      NativeMonitorProperties::mock()
        .friendly_name("Office Dell".into())
        .bounds(Rect::from_xy(1680, 0, 1680, 1050))
        .call(),
    );
    for monitor in [&laptop, &external] {
      attach_container(
        &monitor.clone().into(),
        &state.root_container.clone().into(),
        None,
      )?;
    }
    reconcile_workspace_bindings(&mut state, &config)?;
    let workspace = state
      .workspace_by_name("external")
      .context("Missing external workspace.")?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      external.id()
    );
    activate_workspace(Some("inactive"), None, &mut state, &config)?;
    assert_eq!(
      state
        .workspace_by_name("inactive")
        .context("Missing workspace.")?
        .monitor()
        .context("No monitor.")?
        .id(),
      external.id()
    );

    let mut properties = external.native_properties();
    properties.bounds = Rect::from_xy(-1680, 0, 1680, 1050);
    properties.friendly_name = Some("Home LG".into());
    external.set_native_properties(properties);
    sort_monitors(&state.root_container)?;
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      external.id()
    );
    assert_eq!(
      state
        .workspace_by_name("laptop")
        .context("Missing laptop workspace.")?
        .monitor()
        .context("No monitor.")?
        .id(),
      laptop.id()
    );

    let mut properties = external.native_properties();
    properties.friendly_name = None;
    external.set_native_properties(properties.clone());
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      external.id()
    );
    properties.friendly_name = Some("Other".into());
    external.set_native_properties(properties.clone());
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      laptop.id()
    );

    properties.friendly_name = Some("Office Dell".into());
    external.set_native_properties(properties);
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      external.id()
    );

    config.value.workspaces[1].bind_to_monitor =
      Some(serde_yaml::from_str("main")?);
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(
      workspace.monitor().context("No monitor.")?.id(),
      laptop.id()
    );
    Ok(())
  }

  #[test]
  fn monitor_bindings_swap_without_spare_workspaces() -> anyhow::Result<()>
  {
    let (_event_loop, mut state) = mock_wm_state()?;
    let mut config = UserConfig {
      path: PathBuf::new(),
      value: serde_yaml::from_str(SAMPLE_CONFIG)?,
      value_str: String::new(),
      window_rules_by_event: HashMap::new(),
    };
    config.value.workspaces = serde_yaml::from_str(
      "- name: first\n  bind_to_monitor: 0\n  keep_alive: true\n\
       - name: second\n  bind_to_monitor: 1\n  keep_alive: true\n",
    )?;
    let first = Monitor::mock().call();
    let second = Monitor::mock().call();
    for monitor in [&first, &second] {
      attach_container(
        &monitor.clone().into(),
        &state.root_container.clone().into(),
        None,
      )?;
    }
    reconcile_workspace_bindings(&mut state, &config)?;
    config.value.workspaces[0].bind_to_monitor =
      Some(serde_yaml::from_str("1")?);
    config.value.workspaces[1].bind_to_monitor =
      Some(serde_yaml::from_str("0")?);
    reconcile_workspace_bindings(&mut state, &config)?;
    assert_eq!(first.workspaces()[0].config().name, "second");
    assert_eq!(second.workspaces()[0].config().name, "first");
    assert_eq!(first.child_count(), 1);
    assert_eq!(second.child_count(), 1);
    Ok(())
  }

  #[test]
  fn move_keeps_root_focus_and_redraws_previous_workspace(
  ) -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config = UserConfig {
      path: PathBuf::new(),
      value: serde_yaml::from_str(SAMPLE_CONFIG)?,
      value_str: String::new(),
      window_rules_by_event: HashMap::new(),
    };
    let focused_monitor = Monitor::mock().call();
    let other_monitor = Monitor::mock().call();
    for monitor in [&focused_monitor, &other_monitor] {
      attach_container(
        &monitor.clone().into(),
        &state.root_container.clone().into(),
        None,
      )?;
    }
    let home = Workspace::mock().name("home".to_string()).call();
    let away = Workspace::mock().name("away".to_string()).call();
    let background =
      Workspace::mock().name("background".to_string()).call();
    attach_container(
      &home.clone().into(),
      &focused_monitor.clone().into(),
      None,
    )?;
    attach_container(
      &away.clone().into(),
      &other_monitor.clone().into(),
      None,
    )?;
    attach_container(
      &background.clone().into(),
      &other_monitor.clone().into(),
      None,
    )?;

    move_workspace_to_monitor(
      &background,
      &focused_monitor,
      false,
      &mut state,
      &config,
    )?;
    assert_eq!(
      state
        .root_container
        .borrow_child_focus_order()
        .front()
        .copied(),
      Some(focused_monitor.id())
    );
    assert_eq!(
      focused_monitor
        .displayed_workspace()
        .map(|workspace| workspace.id()),
      Some(home.id())
    );

    state.pending_sync.clear();
    move_workspace_to_monitor(
      &home,
      &other_monitor,
      true,
      &mut state,
      &config,
    )?;
    assert_eq!(
      state
        .root_container
        .borrow_child_focus_order()
        .front()
        .copied(),
      Some(focused_monitor.id())
    );
    assert_eq!(
      other_monitor
        .displayed_workspace()
        .map(|workspace| workspace.id()),
      Some(home.id())
    );
    assert!(state
      .pending_sync
      .containers_to_redraw()
      .contains_key(&away.id()));
    Ok(())
  }

  #[test]
  fn monitor_binding_yaml_validation() -> anyhow::Result<()> {
    let workspace: WorkspaceConfig =
      serde_yaml::from_str("name: legacy\nbind_to_monitor: 0")?;
    assert_eq!(
      workspace
        .bind_to_monitor
        .context("Missing binding.")?
        .resolve(&[(Some("Laptop"), true)]),
      Some(0)
    );
    for binding in ["[]", "'['", "[main, '[']", "-1", "[[0]]"] {
      assert!(
        serde_yaml::from_str::<WorkspaceConfig>(&format!(
          "name: invalid\nbind_to_monitor: {binding}"
        ))
        .is_err(),
        "{binding}"
      );
    }
    Ok(())
  }
}
