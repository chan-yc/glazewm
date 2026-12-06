use anyhow::Context;
use tracing::info;
use wm_common::WmEvent;
use wm_platform::Display;

use crate::{
  commands::{
    container::{
      attach_container, move_container_within_tree, set_focused_descendant,
    },
    workspace::{activate_workspace, sort_workspaces},
  },
  models::{Monitor, NativeMonitorProperties, Workspace},
  traits::{CommonGetters, PositionGetters, WindowGetters},
  user_config::UserConfig,
  wm_state::WmState,
};

pub fn add_monitor(
  native_display: Display,
  native_properties: NativeMonitorProperties,
  state: &mut WmState,
) -> anyhow::Result<Monitor> {
  // Create `Monitor` instance. This uses the working area of the monitor
  // instead of the bounds of the display. The working area excludes
  // taskbars and other reserved display space.
  let monitor = Monitor::new(native_display, native_properties);

  attach_container(
    &monitor.clone().into(),
    &state.root_container.clone().into(),
    None,
  )?;

  info!("Monitor added: {monitor}");

  state.emit_event(WmEvent::MonitorAdded {
    added_monitor: monitor.to_dto()?,
  });

  Ok(monitor)
}

/// Reconciles workspace preferences against the complete monitor topology.
pub fn reconcile_workspace_bindings(
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let monitors = state.monitors();
  // An earlier move can take the displayed slot. Remember who was on
  // screen before any move, so each of those workspaces is shown again
  // on its destination. A later config entry wins when two share one.
  let displayed_before = monitors
    .iter()
    .filter_map(Monitor::displayed_workspace)
    .map(|workspace| workspace.id())
    .collect::<Vec<_>>();
  for workspace_config in &config.value.workspaces {
    let Some(monitor) = workspace_config
      .bind_to_monitor
      .as_ref()
      .and_then(|binding| Monitor::resolve_binding(binding, &monitors))
    else {
      continue;
    };
    let existing_workspace =
      state.workspace_by_name(&workspace_config.name);

    if let Some(existing_workspace) = existing_workspace {
      if existing_workspace
        .monitor()
        .is_some_and(|parent| parent.id() == monitor.id())
      {
        // A later config entry that was already visible must reclaim the
        // screen after an earlier move hid it. Skipping the move is not
        // enough.
        if displayed_before.contains(&existing_workspace.id()) {
          show_previously_displayed(&existing_workspace, &monitor, state);
        }
        continue;
      }
      move_workspace_to_monitor(
        &existing_workspace,
        &monitor,
        displayed_before.contains(&existing_workspace.id()),
        state,
        config,
      )?;
    } else if workspace_config.keep_alive {
      // Activate all `keep_alive` workspaces for this monitor.
      activate_workspace(
        Some(&workspace_config.name),
        Some(monitor.clone()),
        state,
        config,
      )?;
    }
  }

  // Fill empty monitors only after all moves, including swaps, are done.
  // A missing unbound workspace must not skip redraw of the monitors that
  // already moved.
  for monitor in monitors {
    if monitor.child_count() == 0 {
      if let Err(error) =
        activate_workspace(None, Some(monitor), state, config)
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

/// Shows `workspace` on `monitor` without moving it or the root focus.
///
/// The workspace that was on screen is queued for redraw so its windows
/// are hidden. Does nothing when `workspace` is already displayed.
fn show_previously_displayed(
  workspace: &Workspace,
  monitor: &Monitor,
  state: &mut WmState,
) {
  let previous = monitor.displayed_workspace();
  if previous
    .as_ref()
    .is_some_and(|shown| shown.id() == workspace.id())
  {
    return;
  }

  let focused = workspace.clone().into();
  set_focused_descendant(&focused, Some(&focused));
  state
    .pending_sync
    .queue_container_to_redraw(workspace.clone());
  if let Some(previous) = previous {
    state.pending_sync.queue_container_to_redraw(previous);
  }
}

// TODO: Move to its own file once `swap-workspace` PR is merged.
// Ref: https://github.com/glzr-io/glazewm/pull/980.
/// Moves a workspace onto `target_monitor`.
///
/// `move_container_within_tree` can focus the destination monitor when
/// the origin is earlier in the root focus order. That order is restored
/// afterwards. `was_displayed` must be the workspace's state before this
/// reconciliation pass, not after an earlier move in the same pass. When
/// it is true, the workspace becomes the one shown on the destination.
/// Otherwise the destination's displayed workspace stays unchanged. The
/// workspace that loses the screen is queued for redraw. Empty-monitor
/// recovery is left to the caller.
pub fn move_workspace_to_monitor(
  workspace: &Workspace,
  target_monitor: &Monitor,
  was_displayed: bool,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let origin_monitor = workspace.monitor().context("No monitor.")?;
  let previous_displayed = target_monitor.displayed_workspace();
  let root_focus_order =
    state.root_container.borrow_child_focus_order().clone();

  move_container_within_tree(
    &workspace.clone().into(),
    &target_monitor.clone().into(),
    target_monitor.child_count(),
    state,
  )?;

  *state.root_container.borrow_child_focus_order_mut() = root_focus_order;

  let windows = workspace
    .descendants()
    .filter_map(|descendant| descendant.as_window_container().ok());

  for window in windows {
    window.set_has_pending_dpi_adjustment(true);

    window.set_floating_placement(
      window
        .floating_placement()
        .translate_to_center(&workspace.to_rect()?),
    );
  }

  // The end ancestor is the workspace, so the root order restored above
  // is left alone.
  if was_displayed {
    let focused = workspace.clone().into();
    set_focused_descendant(&focused, Some(&focused));
  } else if let Some(previous_displayed) = &previous_displayed {
    if previous_displayed.id() != workspace.id() {
      let focused = previous_displayed.clone().into();
      set_focused_descendant(&focused, Some(&focused));
    }
  }

  state
    .pending_sync
    .queue_container_to_redraw(workspace.clone());
  if was_displayed {
    if let Some(previous_displayed) = previous_displayed {
      if previous_displayed.id() != workspace.id() {
        state
          .pending_sync
          .queue_container_to_redraw(previous_displayed);
      }
    }
  }

  if let Some(displayed_workspace) = origin_monitor.displayed_workspace() {
    state
      .pending_sync
      .queue_container_to_redraw(displayed_workspace);
  }

  sort_workspaces(target_monitor, config)?;

  state.emit_event(WmEvent::WorkspaceUpdated {
    updated_workspace: workspace.to_dto()?,
  });

  Ok(())
}
