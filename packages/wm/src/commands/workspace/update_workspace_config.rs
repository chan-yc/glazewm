use anyhow::Context;
use wm_common::{
  InvokeUpdateWorkspaceConfig, MonitorBinding, WmEvent, WorkspaceConfig,
};

use super::{activate_workspace, sort_workspaces};
use crate::{
  commands::monitor::{
    move_workspace_to_monitor, reconcile_workspace_bindings,
  },
  models::{Monitor, Workspace},
  traits::CommonGetters,
  user_config::UserConfig,
  wm_state::WmState,
};

/// Updates one workspace and, when a monitor selector is included,
/// reapplies bindings until the config file is reloaded.
///
/// A rename is written into the parsed config immediately. A later
/// reconcile would otherwise treat the old `keep_alive` name as missing
/// and activate a second workspace.
pub fn update_workspace_config(
  workspace: &Workspace,
  state: &mut WmState,
  config: &mut UserConfig,
  new_config: &InvokeUpdateWorkspaceConfig,
) -> anyhow::Result<()> {
  let current_config = workspace.config();

  // Validate the workspace name change.
  if let Some(new_name) = &new_config.name {
    if new_name != &current_config.name {
      if let Some(_other_workspace) = state.workspace_by_name(new_name) {
        anyhow::bail!("The workspace \"{}\" already exists", new_name);
      }
      if config
        .value
        .workspaces
        .iter()
        .any(|saved| saved.name == *new_name)
      {
        anyhow::bail!(
          "The workspace \"{new_name}\" is already in the config."
        );
      }
    }
  }

  // Update the config with the incoming values.
  let updated_config = WorkspaceConfig {
    name: new_config
      .name
      .clone()
      .unwrap_or(current_config.name.clone()),
    display_name: new_config
      .display_name
      .clone()
      .or(current_config.display_name.clone()),
    bind_to_monitor: if let Some(binding) = &new_config.bind_to_monitor {
      Some(serde_yaml::from_str(binding).context(
        "Invalid bind_to_monitor value. Use a YAML selector such as 0, main, secondary, or [office, main].",
      )?)
    } else {
      current_config.bind_to_monitor
    },
    keep_alive: new_config.keep_alive.unwrap_or(current_config.keep_alive),
  };

  workspace.set_config(updated_config.clone());

  sort_workspaces(
    &workspace.monitor().context("No displayed workspace.")?,
    config,
  )?;

  if updated_config.name != current_config.name {
    if let Some(saved) = config
      .value
      .workspaces
      .iter_mut()
      .find(|saved| saved.name == current_config.name)
    {
      saved.name.clone_from(&updated_config.name);
    }
  }

  if new_config.bind_to_monitor.is_some() {
    let updated_saved = if let Some(saved) = config
      .value
      .workspaces
      .iter_mut()
      .find(|saved| saved.name == updated_config.name)
    {
      saved
        .bind_to_monitor
        .clone_from(&updated_config.bind_to_monitor);
      true
    } else {
      false
    };

    if updated_saved {
      reconcile_workspace_bindings(state, config)?;
    } else if let Some(binding) = &updated_config.bind_to_monitor {
      move_unbound_workspace(workspace, binding, state, config)?;
    }
  }

  state.emit_event(WmEvent::WorkspaceUpdated {
    updated_workspace: workspace.to_dto()?,
  });

  Ok(())
}

/// Moves a workspace that is not stored in the parsed config.
///
/// Other bindings are left alone. If the origin monitor is emptied, a
/// replacement workspace is activated. A failure to find one is logged
/// and does not fail the command.
fn move_unbound_workspace(
  workspace: &Workspace,
  binding: &MonitorBinding,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let origin = workspace.monitor();
  let was_displayed = origin.as_ref().is_some_and(|monitor| {
    monitor
      .displayed_workspace()
      .is_some_and(|displayed| displayed.id() == workspace.id())
  });
  let current_id = origin.as_ref().map(CommonGetters::id);
  let Some(target) = Monitor::resolve_binding(binding, &state.monitors())
  else {
    return Ok(());
  };
  if current_id == Some(target.id()) {
    return Ok(());
  }

  move_workspace_to_monitor(
    workspace,
    &target,
    was_displayed,
    state,
    config,
  )?;
  if let Some(origin) = origin {
    if origin.child_count() == 0 {
      if let Err(error) =
        activate_workspace(None, Some(origin), state, config)
      {
        tracing::warn!(
          %error,
          "Failed to assign a workspace to an empty monitor."
        );
      }
    }
  }
  Ok(())
}
