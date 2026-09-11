use anyhow::Context;
use wm_common::{TilingDirection, WindowState};
use wm_platform::Direction;

use super::set_focused_descendant;
use crate::{
  models::{Container, TilingContainer},
  traits::{CommonGetters, TilingDirectionGetters, WindowGetters},
  wm_state::WmState,
};

/// Focuses directionally, optionally wrapping tiled focus within its
/// workspace.
pub fn focus_in_direction(
  origin_container: &Container,
  direction: &Direction,
  wrap_around_workspace: bool,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let focus_target = match origin_container {
    Container::TilingWindow(_) => {
      // If a suitable focus target isn't found in the current workspace,
      // attempt to find a workspace in the given direction.
      tiling_focus_target(origin_container, direction)?.map_or_else(
        || {
          if wrap_around_workspace {
            wrapped_focus_target(origin_container, direction)
          } else {
            workspace_focus_target(origin_container, direction, state)
          }
        },
        |container| Ok(Some(container)),
      )?
    }
    Container::NonTilingWindow(ref non_tiling_window) => {
      match non_tiling_window.state() {
        WindowState::Floating(_) => {
          floating_focus_target(origin_container, direction)
        }
        WindowState::Fullscreen(_) => {
          if wrap_around_workspace {
            wrapped_focus_target(origin_container, direction)?
          } else {
            workspace_focus_target(origin_container, direction, state)?
          }
        }
        _ => None,
      }
    }
    Container::Workspace(_) => {
      if wrap_around_workspace {
        origin_container
          .as_workspace()
          .and_then(|workspace| {
            workspace.descendant_in_direction(&direction.inverse())
          })
          .map(Into::into)
      } else {
        workspace_focus_target(origin_container, direction, state)?
      }
    }
    _ => None,
  };

  // Set focus to the target container.
  if let Some(focus_target) = focus_target {
    set_focused_descendant(&focus_target, None);
    state.pending_sync.queue_focus_change().queue_cursor_jump();
  }

  Ok(())
}

/// Gets the opposite tiled edge of the current workspace.
fn wrapped_focus_target(
  origin_container: &Container,
  direction: &Direction,
) -> anyhow::Result<Option<Container>> {
  let workspace = origin_container.workspace().context("No workspace.")?;
  Ok(
    workspace
      .descendant_in_direction(&direction.inverse())
      .map(Into::into),
  )
}

fn floating_focus_target(
  origin_container: &Container,
  direction: &Direction,
) -> Option<Container> {
  let is_floating = |sibling: &Container| {
    sibling.as_non_tiling_window().is_some_and(|window| {
      matches!(window.state(), WindowState::Floating(_))
    })
  };

  let mut floating_siblings =
    origin_container.siblings().filter(is_floating);

  // Wrap if next/previous floating window is not found.
  match direction {
    Direction::Left => origin_container
      .next_siblings()
      .find(is_floating)
      .or_else(|| floating_siblings.last()),
    Direction::Right => origin_container
      .prev_siblings()
      .find(is_floating)
      .or_else(|| floating_siblings.next()),
    // Cannot focus vertically from a floating window.
    _ => None,
  }
}

/// Gets a focus target within the current workspace. Traverse upwards from
/// the origin container to find an adjacent container that can be focused.
fn tiling_focus_target(
  origin_container: &Container,
  direction: &Direction,
) -> anyhow::Result<Option<Container>> {
  let tiling_direction = TilingDirection::from_direction(direction);
  let mut origin_or_ancestor = origin_container.clone();

  // Traverse upwards from the focused container. Stop searching when a
  // workspace is encountered.
  while !origin_or_ancestor.is_workspace() {
    let parent = origin_or_ancestor
      .parent()
      .and_then(|parent| parent.as_direction_container().ok())
      .context("No direction container.")?;

    // Skip if the tiling direction doesn't match.
    if parent.tiling_direction() != tiling_direction {
      origin_or_ancestor = parent.into();
      continue;
    }

    // Get the next/prev tiling sibling depending on the tiling direction.
    let focus_target = match direction {
      Direction::Up | Direction::Left => origin_or_ancestor
        .prev_siblings()
        .find_map(|c| c.as_tiling_container().ok()),
      _ => origin_or_ancestor
        .next_siblings()
        .find_map(|c| c.as_tiling_container().ok()),
    };

    match focus_target {
      Some(target) => {
        // Return once a suitable focus target is found.
        return Ok(match target {
          TilingContainer::TilingWindow(_) => Some(target.into()),
          TilingContainer::Split(split) => split
            .descendant_in_direction(&direction.inverse())
            .map(Into::into),
        });
      }
      None => origin_or_ancestor = parent.into(),
    }
  }

  Ok(None)
}

/// Gets a focus target outside of the current workspace in the given
/// direction.
///
/// This will descend into the workspace in the given direction, and will
/// always return a tiling container. This makes it different from the
/// `focus_workspace` command with `FocusWorkspaceTarget::Direction`.
fn workspace_focus_target(
  origin_container: &Container,
  direction: &Direction,
  state: &WmState,
) -> anyhow::Result<Option<Container>> {
  let monitor = origin_container.monitor().context("No monitor.")?;

  let target_workspace = state
    .monitor_in_direction(&monitor, direction)?
    .and_then(|monitor| monitor.displayed_workspace());

  let focused_fullscreen = target_workspace
    .as_ref()
    .and_then(|workspace| workspace.descendant_focus_order().next())
    .filter(|focused| match focused {
      Container::NonTilingWindow(window) => {
        matches!(window.state(), WindowState::Fullscreen(_))
      }
      _ => false,
    });

  let focus_target = focused_fullscreen
    .or_else(|| {
      target_workspace.as_ref().and_then(|workspace| {
        workspace
          .descendant_in_direction(&direction.inverse())
          .map(Into::into)
      })
    })
    .or(target_workspace.map(Into::into));

  Ok(focus_target)
}

#[cfg(test)]
mod tests {
  use wm_common::TilingLayout;

  use super::*;
  use crate::{
    commands::container::attach_container,
    models::{Monitor, SplitContainer, TilingWindow, Workspace},
    test_utils::mock_wm_state,
  };

  /// Wraps both edges on each axis without leaving the current workspace.
  #[test]
  fn workspace_wrap_handles_tiles_and_stacks() -> anyhow::Result<()> {
    for layout in [TilingLayout::Tiles, TilingLayout::Accordion] {
      for (forward, backward) in [
        (Direction::Right, Direction::Left),
        (Direction::Down, Direction::Up),
      ] {
        let (_event_loop, mut state) = mock_wm_state()?;
        let first = TilingWindow::mock().call();
        let last = TilingWindow::mock().call();
        let split = SplitContainer::mock()
          .tiling_layout(layout.clone())
          .tiling_direction(TilingDirection::from_direction(&forward))
          .tiling_containers(vec![
            first.clone().into(),
            last.clone().into(),
          ])
          .call();
        let workspace = Workspace::mock()
          .tiling_direction(
            TilingDirection::from_direction(&forward).inverse(),
          )
          .tiling_containers(vec![split.into()])
          .call();
        let monitor = Monitor::mock().workspaces(vec![workspace]).call();
        attach_container(
          &monitor.into(),
          &state.root_container.clone().into(),
          None,
        )?;
        set_focused_descendant(&last.clone().into(), None);
        focus_in_direction(
          &last.clone().into(),
          &forward,
          false,
          &mut state,
        )?;
        assert!(last.has_focus(None));
        focus_in_direction(
          &last.clone().into(),
          &forward,
          true,
          &mut state,
        )?;
        assert!(first.has_focus(None));
        focus_in_direction(
          &first.clone().into(),
          &backward,
          true,
          &mut state,
        )?;
        assert!(last.has_focus(None));
        focus_in_direction(&first.into(), &forward, true, &mut state)?;
        assert!(last.has_focus(None));
      }
    }
    Ok(())
  }

  /// Keeps legacy monitor crossing and bounds single-window wrapping.
  #[test]
  fn workspace_wrap_preserves_monitor_behavior() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let first = TilingWindow::mock().call();
    let second = TilingWindow::mock().call();
    for (index, window) in
      [first.clone(), second.clone()].into_iter().enumerate()
    {
      let workspace = Workspace::mock()
        .tiling_containers(vec![window.into()])
        .call();
      let monitor = Monitor::mock()
        .bounds(wm_platform::Rect::from_xy(
          i32::try_from(index)? * 1680,
          0,
          1680,
          1050,
        ))
        .workspaces(vec![workspace])
        .call();
      attach_container(
        &monitor.into(),
        &state.root_container.clone().into(),
        None,
      )?;
    }
    set_focused_descendant(&first.clone().into(), None);
    focus_in_direction(
      &first.clone().into(),
      &Direction::Right,
      true,
      &mut state,
    )?;
    assert!(first.has_focus(None));
    focus_in_direction(
      &first.into(),
      &Direction::Right,
      false,
      &mut state,
    )?;
    assert!(second.has_focus(None));
    let empty = Workspace::mock().call();
    focus_in_direction(
      &empty.into(),
      &Direction::Right,
      true,
      &mut state,
    )?;
    assert!(second.has_focus(None));
    Ok(())
  }

  /// Checks sibling navigation along both accordion orientations.
  #[test]
  fn accordion_focus_follows_orientation() -> anyhow::Result<()> {
    for (orientation, forward, backward) in [
      (
        TilingDirection::Horizontal,
        Direction::Right,
        Direction::Left,
      ),
      (TilingDirection::Vertical, Direction::Down, Direction::Up),
    ] {
      let first = TilingWindow::mock().call();
      let second = TilingWindow::mock().call();
      let _workspace = Workspace::mock()
        .tiling_direction(orientation)
        .tiling_layout(TilingLayout::Accordion)
        .tiling_containers(vec![
          first.clone().into(),
          second.clone().into(),
        ])
        .call();
      assert_eq!(
        tiling_focus_target(&first.clone().into(), &forward)?
          .map(|target| target.id()),
        Some(second.id())
      );
      assert_eq!(
        tiling_focus_target(&second.clone().into(), &backward)?
          .map(|target| target.id()),
        Some(first.id())
      );
      assert!(tiling_focus_target(&second.into(), &forward)?.is_none());
    }
    Ok(())
  }
}
