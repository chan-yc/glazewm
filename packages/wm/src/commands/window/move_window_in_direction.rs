use anyhow::Context;
use wm_common::{TilingDirection, TilingLayout, WindowState};
use wm_platform::{Direction, Rect};

use crate::{
  commands::container::{
    flatten_child_split_containers, flatten_split_container,
    move_container_within_tree, release_singleton_split,
    resize_tiling_container, set_focused_descendant,
    wrap_in_split_container,
  },
  models::{
    DirectionContainer, Monitor, NonTilingWindow, SplitContainer,
    TilingContainer, TilingWindow, WindowContainer,
  },
  traits::{
    CommonGetters, PositionGetters, TilingDirectionGetters,
    TilingLayoutGetters, WindowGetters,
  },
  user_config::UserConfig,
  wm_state::WmState,
};

/// The distance in pixels to snap the window to the monitor's edge.
const SNAP_DISTANCE: i32 = 15;

pub fn move_window_in_direction(
  window: WindowContainer,
  direction: &Direction,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  match window {
    WindowContainer::TilingWindow(window) => {
      move_tiling_window(window, direction, state, config)
    }
    WindowContainer::NonTilingWindow(non_tiling_window) => {
      match non_tiling_window.state() {
        WindowState::Floating(_) => {
          move_floating_window(non_tiling_window, direction, state)
        }
        WindowState::Fullscreen(_) => move_to_workspace_in_direction(
          &non_tiling_window.into(),
          direction,
          state,
        ),
        _ => Ok(()),
      }
    }
  }
}

fn move_tiling_window(
  window_to_move: TilingWindow,
  direction: &Direction,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  peel_tiles_singleton(&window_to_move)?;

  if let Some(accordion) = accordion_slot_beside_siblings(&window_to_move)
  {
    if !accordion_slot_move_changes_tree(&accordion, direction, state)? {
      return Ok(());
    }
    flatten_split_container(accordion)?;
  } else if let Some(split_parent) = window_to_move
    .parent()
    .and_then(|parent| parent.as_split().cloned())
  {
    if split_parent.child_count() == 1 {
      release_singleton_split(&split_parent)?;
    }
  }

  let parent = window_to_move
    .direction_container()
    .context("No direction container.")?;

  let has_matching_tiling_direction = parent.tiling_direction()
    == TilingDirection::from_direction(direction);

  // Attempt to swap or move the window into a sibling container.
  if has_matching_tiling_direction {
    if let Some(sibling) =
      tiling_sibling_in_direction(&window_to_move, direction)
    {
      return move_to_sibling_container(
        window_to_move,
        sibling,
        direction,
        state,
      );
    }
  }

  // Attempt to move the window to workspace in given direction.
  if (has_matching_tiling_direction
    || window_to_move.tiling_siblings().count() == 0)
    && parent.is_workspace()
  {
    return move_to_workspace_in_direction(
      &window_to_move.into(),
      direction,
      state,
    );
  }

  // The window cannot be moved within the parent container, so traverse
  // upwards to find an ancestor that has the correct tiling direction.
  let target_ancestor = parent.ancestors().find_map(|ancestor| {
    ancestor.as_direction_container().ok().filter(|ancestor| {
      ancestor.tiling_direction()
        == TilingDirection::from_direction(direction)
    })
  });

  match target_ancestor {
    // If there is no suitable ancestor, then change the tiling direction
    // of the workspace.
    None => invert_workspace_tiling_direction(
      window_to_move,
      direction,
      state,
      config,
    ),
    // Otherwise, move the container into the given ancestor. This could
    // simply be the container's direct parent.
    Some(target_ancestor) => insert_into_ancestor(
      &window_to_move,
      &target_ancestor,
      direction,
      state,
    ),
  }
}

/// Hoists a window out of a one-child tiles split.
///
/// An accordion that still has siblings is left in place, so the
/// following slot check sees the window as its direct child.
fn peel_tiles_singleton(window: &TilingWindow) -> anyhow::Result<()> {
  let Some(split_parent) = window
    .parent()
    .and_then(|parent| parent.as_split().cloned())
  else {
    return Ok(());
  };
  if split_parent.child_count() == 1
    && split_parent.tiling_layout() != TilingLayout::Accordion
  {
    release_singleton_split(&split_parent)?;
  }
  Ok(())
}

/// A one-window accordion whose parent has other tiling children.
fn accordion_slot_beside_siblings(
  window: &TilingWindow,
) -> Option<SplitContainer> {
  let accordion = window
    .parent()
    .and_then(|parent| parent.as_split().cloned())
    .filter(|split| {
      split.child_count() == 1
        && split.tiling_layout() == TilingLayout::Accordion
    })?;
  let parent = accordion.parent()?;
  (parent.tiling_children().count() > 1).then_some(accordion)
}

/// Whether moving `accordion` in `direction` would change the tree.
///
/// An edge move on a workspace is unchanged when the neighboring monitor
/// has no workspace. Every other slot move swaps, crosses monitors,
/// inserts into an ancestor, or inverts the workspace.
fn accordion_slot_move_changes_tree(
  accordion: &SplitContainer,
  direction: &Direction,
  state: &WmState,
) -> anyhow::Result<bool> {
  let parent = accordion
    .parent()
    .context("No parent.")?
    .as_direction_container()
    .context("No direction container.")?;
  let matches_direction = parent.tiling_direction()
    == TilingDirection::from_direction(direction);
  if !matches_direction {
    return Ok(true);
  }

  let sibling = match direction {
    Direction::Up | Direction::Left => accordion
      .prev_siblings()
      .find_map(|sibling| sibling.as_tiling_container().ok()),
    _ => accordion
      .next_siblings()
      .find_map(|sibling| sibling.as_tiling_container().ok()),
  };
  if sibling.is_some() {
    return Ok(true);
  }

  if parent.is_workspace() {
    let monitor = accordion.monitor().context("No monitor.")?;
    let target_workspace = state
      .monitor_in_direction(&monitor, direction)?
      .and_then(|monitor| monitor.displayed_workspace());
    return Ok(target_workspace.is_some());
  }

  Ok(true)
}

/// Gets the next sibling `TilingWindow` or `SplitContainer` in the given
/// direction.
fn tiling_sibling_in_direction(
  window: &TilingWindow,
  direction: &Direction,
) -> Option<TilingContainer> {
  match direction {
    Direction::Up | Direction::Left => window
      .prev_siblings()
      .find_map(|sibling| sibling.as_tiling_container().ok()),
    _ => window
      .next_siblings()
      .find_map(|sibling| sibling.as_tiling_container().ok()),
  }
}

fn move_to_sibling_container(
  window_to_move: TilingWindow,
  target_sibling: TilingContainer,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let parent = window_to_move.parent().context("No parent.")?;

  match target_sibling {
    TilingContainer::TilingWindow(sibling_window) => {
      // Swap the window with sibling in given direction.
      move_container_within_tree(
        &window_to_move.clone().into(),
        &parent,
        sibling_window.index(),
        state,
      )?;

      state
        .pending_sync
        .queue_container_to_redraw(sibling_window)
        .queue_container_to_redraw(window_to_move);
      if parent.as_direction_container()?.tiling_layout()
        == TilingLayout::Accordion
      {
        state
          .pending_sync
          .queue_containers_to_redraw(parent.tiling_children());
      }
    }
    TilingContainer::Split(sibling_split) => {
      let sibling_descendant =
        sibling_split.descendant_in_direction(&direction.inverse());

      // Move the window into the sibling split container.
      if let Some(sibling_descendant) = sibling_descendant {
        let target_parent = sibling_descendant
          .direction_container()
          .context("No direction container.")?;

        let has_matching_tiling_direction =
          TilingDirection::from_direction(direction)
            == target_parent.tiling_direction();

        let target_index = match direction {
          Direction::Down | Direction::Right
            if has_matching_tiling_direction =>
          {
            sibling_descendant.index()
          }
          _ => sibling_descendant.index() + 1,
        };

        move_container_within_tree(
          &window_to_move.into(),
          &target_parent.clone().into(),
          target_index,
          state,
        )?;

        state
          .pending_sync
          .queue_container_to_redraw(target_parent)
          .queue_containers_to_redraw(parent.tiling_children());
      }
    }
  }

  Ok(())
}

fn move_to_workspace_in_direction(
  window_to_move: &WindowContainer,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let parent = window_to_move.parent().context("No parent.")?;
  let workspace = window_to_move.workspace().context("No workspace.")?;
  let monitor = parent.monitor().context("No monitor.")?;

  let target_workspace = state
    .monitor_in_direction(&monitor, direction)?
    .and_then(|monitor| monitor.displayed_workspace());

  if let Some(target_workspace) = target_workspace {
    // Since the window is crossing monitors, adjustments might need to be
    // made because of DPI.
    if monitor.has_dpi_difference(&target_workspace.clone().into())? {
      window_to_move.set_has_pending_dpi_adjustment(true);
    }

    // Update floating placement since the window has to cross monitors.
    window_to_move.set_floating_placement(
      window_to_move
        .floating_placement()
        .translate_to_center(&target_workspace.to_rect()?),
    );

    if let WindowContainer::NonTilingWindow(window_to_move) =
      &window_to_move
    {
      window_to_move.set_insertion_target(None);
    }

    let target_index = match direction {
      Direction::Down | Direction::Right => 0,
      _ => target_workspace.child_count(),
    };

    // Focus should be reassigned within the original workspace after the
    // window is moved out. For example, if the focus order is 1. tiling
    // window and 2. fullscreen window, then we'd want to retain focus on a
    // tiling window on move.
    let focus_target = state.focus_target_after_removal(window_to_move);

    move_container_within_tree(
      &window_to_move.clone().into(),
      &target_workspace.clone().into(),
      target_index,
      state,
    )?;

    if let Some(focus_target) = focus_target {
      set_focused_descendant(
        &focus_target,
        Some(&workspace.clone().into()),
      );
    }

    state
      .pending_sync
      .queue_container_to_redraw(window_to_move.clone())
      .queue_containers_to_redraw(target_workspace.tiling_children())
      .queue_containers_to_redraw(parent.tiling_children())
      .queue_cursor_jump()
      .queue_workspace_to_reorder(target_workspace);
  }

  Ok(())
}

fn invert_workspace_tiling_direction(
  window_to_move: TilingWindow,
  direction: &Direction,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let workspace = window_to_move.workspace().context("No workspace.")?;

  // Get top-level tiling children of the workspace.
  let workspace_children = workspace
    .tiling_children()
    .filter(|container| container.id() != window_to_move.id())
    .collect::<Vec<_>>();

  // Create a new split container to wrap the window's siblings. For
  // example, in the layout H[1 V[2 3]] where container 3 is moved down,
  // we create a split container around 1 and 2. This results in
  // H[H[1 V[2 3]]], and V[H[1 V[2]] 3] after the tiling direction change.
  if workspace_children.len() > 1 {
    let split_container = SplitContainer::new(
      workspace.tiling_direction(),
      config.value.gaps.clone(),
    );
    split_container.set_tiling_layout(workspace.tiling_layout());

    wrap_in_split_container(
      &split_container,
      &workspace.clone().into(),
      &workspace_children,
    )?;
  }

  // Invert the tiling direction of the workspace.
  workspace.set_tiling_direction(workspace.tiling_direction().inverse());
  workspace.set_tiling_layout(TilingLayout::Tiles);

  let target_index = match direction {
    Direction::Left | Direction::Up => 0,
    _ => workspace.child_count(),
  };

  // Depending on the direction, place the window either before or after
  // the split container.
  move_container_within_tree(
    &window_to_move.clone().into(),
    &workspace.clone().into(),
    target_index,
    state,
  )?;

  // Workspace might have redundant split containers after the tiling
  // direction change. For example, V[H[1 2] 3] where container 3 is moved
  // up results in H[3 H[1 2]], and needs to be flattened to H[3 1 2].
  flatten_child_split_containers(&workspace.clone().into())?;

  // Resize the window such that the split container and window are each
  // 0.5.
  resize_tiling_container(&window_to_move.into(), 0.5);

  state
    .pending_sync
    .queue_containers_to_redraw(workspace.tiling_children());

  Ok(())
}

fn insert_into_ancestor(
  window_to_move: &TilingWindow,
  target_ancestor: &DirectionContainer,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  // Traverse upwards to find container whose parent is the target
  // ancestor. Then, depending on the direction, insert before or after
  // that container.
  let window_ancestor = window_to_move
    .ancestors()
    .find(|container| {
      container
        .parent()
        .is_some_and(|parent| parent == target_ancestor.clone().into())
    })
    .context("Window ancestor not found.")?;

  let target_index = match direction {
    Direction::Up | Direction::Left => window_ancestor.index(),
    _ => window_ancestor.index() + 1,
  };

  // Move the window into the container above.
  move_container_within_tree(
    &window_to_move.clone().into(),
    &target_ancestor.clone().into(),
    target_index,
    state,
  )?;

  state
    .pending_sync
    .queue_containers_to_redraw(target_ancestor.tiling_children());

  Ok(())
}

fn move_floating_window(
  window_to_move: NonTilingWindow,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let new_position =
    new_floating_position(&window_to_move, direction, state)?;

  if let Some((position_rect, target_monitor)) = new_position {
    let monitor = window_to_move.monitor().context("No monitor.")?;

    // Mark window as needing DPI adjustment if it crosses monitors. The
    // handler for `PlatformEvent::LocationChanged` will update the
    // window's workspace if it goes out of bounds of its current
    // workspace.
    if monitor.id() != target_monitor.id()
      && monitor.has_dpi_difference(&target_monitor.into())?
    {
      window_to_move.set_has_pending_dpi_adjustment(true);
    }

    window_to_move.set_floating_placement(position_rect);
    state.pending_sync.queue_container_to_redraw(window_to_move);
  }

  Ok(())
}

/// Returns a tuple of the new floating position and the target monitor.
fn new_floating_position(
  window_to_move: &NonTilingWindow,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<Option<(Rect, Monitor)>> {
  let monitor = window_to_move.monitor().context("No monitor.")?;
  let monitor_rect = monitor.native_properties().working_area;
  let window_pos = window_to_move.native_properties().frame;

  let is_on_monitor_edge = match direction {
    Direction::Up => window_pos.top == monitor_rect.top,
    Direction::Down => window_pos.bottom == monitor_rect.bottom,
    Direction::Left => window_pos.left == monitor_rect.left,
    Direction::Right => window_pos.right == monitor_rect.right,
  };

  // Window is on the edge of the monitor and should be moved to a
  // different monitor in the given direction.
  if is_on_monitor_edge {
    let next_monitor = state.monitor_in_direction(&monitor, direction)?;

    if let Some(next_monitor) = next_monitor {
      let monitor_rect = next_monitor.native().working_area()?.clone();

      let position = snap_to_monitor_edge(
        &window_pos,
        &monitor_rect,
        &direction.inverse(),
      )
      .clamp(&monitor_rect);

      return Ok(Some((position, next_monitor)));
    }

    return Ok(None);
  }

  let (monitor_length, window_length) = match direction {
    Direction::Up | Direction::Down => {
      (monitor_rect.height(), window_pos.height())
    }
    _ => (monitor_rect.width(), window_pos.width()),
  };

  let length_delta = monitor_length - window_length;

  // Calculate the distance the window should move based on the ratio of
  // the window's length to the monitor's length.
  #[allow(clippy::cast_precision_loss)]
  let move_distance = match window_length as f32 / monitor_length as f32 {
    x if (0.0..0.2).contains(&x) => length_delta / 5,
    x if (0.2..0.4).contains(&x) => length_delta / 4,
    x if (0.4..0.6).contains(&x) => length_delta / 3,
    _ => length_delta / 2,
  };

  // Snap the window to the current monitor's edge if it's within 15px of
  // it after the move.
  let should_snap_to_edge = match direction {
    Direction::Up => {
      window_pos.top - move_distance - SNAP_DISTANCE < monitor_rect.top
    }
    Direction::Down => {
      window_pos.bottom + move_distance + SNAP_DISTANCE
        > monitor_rect.bottom
    }
    Direction::Left => {
      window_pos.left - move_distance - SNAP_DISTANCE < monitor_rect.left
    }
    Direction::Right => {
      window_pos.right + move_distance + SNAP_DISTANCE > monitor_rect.right
    }
  };

  if should_snap_to_edge {
    let position =
      snap_to_monitor_edge(&window_pos, &monitor_rect, direction);

    return Ok(Some((position, monitor)));
  }

  // Snap the window to the current monitor's inverse edge if it's in
  // between two monitors or outside the bounds of the current monitor.
  let should_snap_to_inverse_edge = match direction {
    Direction::Up => window_pos.bottom > monitor_rect.bottom,
    Direction::Down => window_pos.top < monitor_rect.top,
    Direction::Left => window_pos.right > monitor_rect.right,
    Direction::Right => window_pos.left < monitor_rect.left,
  };

  let position = if should_snap_to_inverse_edge {
    snap_to_monitor_edge(&window_pos, &monitor_rect, &direction.inverse())
  } else {
    window_pos.translate_in_direction(direction, move_distance)
  };

  Ok(Some((position, monitor)))
}

fn snap_to_monitor_edge(
  window_pos: &Rect,
  monitor_rect: &Rect,
  edge: &Direction,
) -> Rect {
  let (x, y) = match edge {
    Direction::Up => (window_pos.x(), monitor_rect.top),
    Direction::Down => {
      (window_pos.x(), monitor_rect.bottom - window_pos.height())
    }
    Direction::Left => (monitor_rect.left, window_pos.y()),
    Direction::Right => {
      (monitor_rect.right - window_pos.width(), window_pos.y())
    }
  };

  window_pos.translate_to_coordinates(x, y)
}

#[cfg(test)]
mod accordion_tests {
  use super::*;
  use crate::{
    models::{Monitor, Workspace},
    test_utils::mock_wm_state,
  };

  /// Checks that an accordion swap preserves MRU and redraws every
  /// sibling.
  #[test]
  fn accordion_swap_redraws_all_children() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let windows = (0..4)
      .map(|_| TilingWindow::mock().call())
      .collect::<Vec<_>>();
    let workspace = Workspace::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(windows.iter().cloned().map(Into::into).collect())
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    set_focused_descendant(&windows[1].clone().into(), None);
    let focus_order = workspace.borrow_child_focus_order().clone();

    move_to_sibling_container(
      windows[1].clone(),
      windows[2].clone().into(),
      &Direction::Right,
      &mut state,
    )?;

    assert_eq!(workspace.children()[2].id(), windows[1].id());
    assert_eq!(*workspace.borrow_child_focus_order(), focus_order);
    assert_eq!(state.pending_sync.containers_to_redraw().len(), 4);
    Ok(())
  }

  /// Promotes a sole accordion instead of dropping it on a no-op move.
  #[test]
  fn move_promotes_sole_accordion_when_no_neighbor_monitor(
  ) -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let window = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![split.into()])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Right,
      &mut state,
      &config,
    )?;

    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.children()[0].id(), window.id());
    Ok(())
  }

  /// Swaps a one-window accordion with the neighboring slot.
  #[test]
  fn move_swaps_accordion_slot_with_sibling() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        sibling.clone().into(),
        accordion.clone().into(),
      ])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Left,
      &mut state,
      &config,
    )?;

    assert!(accordion.is_detached());
    assert_eq!(workspace.children()[0].id(), window.id());
    assert_eq!(workspace.children()[1].id(), sibling.id());
    assert!(workspace.children().iter().all(|child| !child.is_split()));
    Ok(())
  }

  /// Leaves the accordion in place when an edge move has no monitor.
  #[test]
  fn edge_move_without_monitor_keeps_accordion() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        accordion.clone().into(),
        sibling.clone().into(),
      ])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Left,
      &mut state,
      &config,
    )?;

    assert!(!accordion.is_detached());
    assert_eq!(accordion.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(accordion.children()[0].id(), window.id());
    assert_eq!(workspace.children()[0].id(), accordion.id());
    assert_eq!(workspace.children()[1].id(), sibling.id());
    Ok(())
  }

  /// Moves a window wrapped in a one-child tiles split by the accordion
  /// slot.
  #[test]
  fn move_hoists_tiles_wrapper_before_slot_swap() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let tiles = SplitContainer::mock()
      .tiling_containers(vec![window.clone().into()])
      .call();
    let accordion = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![tiles.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        sibling.clone().into(),
        accordion.clone().into(),
      ])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Left,
      &mut state,
      &config,
    )?;

    assert!(accordion.is_detached());
    assert!(tiles.is_detached());
    assert_eq!(workspace.children()[0].id(), window.id());
    assert_eq!(workspace.children()[1].id(), sibling.id());
    Ok(())
  }

  /// Keeps the accordion when a wrapped window has nowhere to move.
  #[test]
  fn edge_move_keeps_accordion_around_tiles_wrapper() -> anyhow::Result<()>
  {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let tiles = SplitContainer::mock()
      .tiling_containers(vec![window.clone().into()])
      .call();
    let accordion = SplitContainer::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![tiles.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        accordion.clone().into(),
        sibling.clone().into(),
      ])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Left,
      &mut state,
      &config,
    )?;

    assert!(!accordion.is_detached());
    assert!(tiles.is_detached());
    assert_eq!(accordion.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(accordion.children()[0].id(), window.id());
    assert_eq!(workspace.children()[0].id(), accordion.id());
    Ok(())
  }

  /// Inverts from the hoisted window instead of wrapping its sibling.
  #[test]
  fn perpendicular_move_does_not_wrap_sibling() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![sibling.clone().into(), accordion.into()])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    move_window_in_direction(
      window.clone().into(),
      &Direction::Up,
      &mut state,
      &config,
    )?;

    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.children()[0].id(), window.id());
    assert_eq!(workspace.children()[1].id(), sibling.id());
    assert!(workspace.children().iter().all(|child| !child.is_split()));
    Ok(())
  }

  /// Moves an accordion at the workspace edge onto the next monitor.
  #[test]
  fn edge_move_crosses_to_next_monitor() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config =
      UserConfig::from_value(wm_common::ParsedConfig::default());
    let sibling = TilingWindow::mock().call();
    let window = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let origin_workspace = Workspace::mock()
      .name("origin".to_string())
      .tiling_containers(vec![
        sibling.clone().into(),
        accordion.clone().into(),
      ])
      .call();
    let target_workspace =
      Workspace::mock().name("target".to_string()).call();
    let origin = Monitor::mock()
      .workspaces(vec![origin_workspace.clone()])
      .call();
    let target = Monitor::mock()
      .workspaces(vec![target_workspace.clone()])
      .call();
    let mut properties = target.native_properties();
    properties.bounds = Rect::from_xy(1680, 0, 1680, 1050);
    target.set_native_properties(properties);
    crate::commands::container::attach_container(
      &origin.into(),
      &state.root_container.clone().into(),
      None,
    )?;
    crate::commands::container::attach_container(
      &target.into(),
      &state.root_container.clone().into(),
      None,
    )?;

    move_window_in_direction(
      window.clone().into(),
      &Direction::Right,
      &mut state,
      &config,
    )?;

    assert_eq!(
      window.workspace().context("No workspace.")?.id(),
      target_workspace.id()
    );
    assert!(accordion.is_detached());
    assert_eq!(origin_workspace.children()[0].id(), sibling.id());
    Ok(())
  }
}
