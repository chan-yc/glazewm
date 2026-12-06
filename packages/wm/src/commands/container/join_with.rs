use anyhow::{bail, Context};
use wm_common::{TilingDirection, WmEvent};
use wm_platform::Direction;

use super::{
  attach_container, detach_container, set_focused_descendant,
  wrap_in_split_container,
};
use crate::{
  models::{Container, SplitContainer},
  traits::{CommonGetters, TilingDirectionGetters, TilingSizeGetters},
  wm_state::WmState,
};

/// Groups a tiling window with its nearest directional sibling subtree.
///
/// Creates a tiled split perpendicular to the sibling's parent. Does not
/// cross workspace boundaries or change the currently focused window.
pub fn join_with(
  container: Container,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let window = container
    .as_tiling_window()
    .context("Join requires a tiling window.")?;
  let workspace = window.workspace().context("No workspace.")?;
  let focused = state.focused_container();
  let axis = TilingDirection::from_direction(direction);
  let mut branch = container.clone();

  while let Some(parent) = branch
    .parent()
    .and_then(|parent| parent.as_direction_container().ok())
  {
    if parent.tiling_direction() == axis {
      let target = match direction {
        Direction::Left | Direction::Up => branch
          .prev_siblings()
          .find_map(|sibling| sibling.as_tiling_container().ok()),
        Direction::Right | Direction::Down => branch
          .next_siblings()
          .find_map(|sibling| sibling.as_tiling_container().ok()),
      };
      if let Some(target) = target {
        let split = SplitContainer::new(
          parent.tiling_direction().inverse(),
          window.gaps_config().clone(),
        );
        wrap_in_split_container(&split, &parent.into(), &[target])?;
        detach_container(container.clone())?;
        let index = match direction {
          Direction::Right | Direction::Down => 0,
          Direction::Left | Direction::Up => split.child_count(),
        };
        attach_container(&container, &split.clone().into(), Some(index))?;
        set_focused_descendant(&container, Some(&split.clone().into()));
        if let Some(focused) = focused {
          set_focused_descendant(&focused, None);
        }
        state
          .pending_sync
          .queue_container_to_redraw(workspace.clone())
          .queue_workspace_to_reorder(workspace);
        if container.has_focus(None) {
          state.emit_event(WmEvent::FocusedContainerMoved {
            focused_container: container.to_dto()?,
          });
        }
        return Ok(());
      }
    }
    branch = parent.into();
  }
  bail!("No tiling windows in the specified direction.")
}

#[cfg(test)]
mod tests {
  use wm_common::TilingLayout;

  use super::*;
  use crate::{
    commands::container::set_tiling_layout,
    models::{Monitor, TilingWindow, Workspace},
    test_utils::mock_wm_state,
    traits::TilingLayoutGetters,
  };

  /// Checks grouping two windows leaves a third outside the stack.
  #[test]
  fn join_with_two_of_three_windows() -> anyhow::Result<()> {
    for (direction, source_index, target_index) in [
      (Direction::Right, 0, 1),
      (Direction::Left, 1, 0),
      (Direction::Down, 0, 1),
      (Direction::Up, 1, 0),
    ] {
      let (_event_loop, mut state) = mock_wm_state()?;
      let windows = (0..3)
        .map(|_| TilingWindow::mock().call())
        .collect::<Vec<_>>();
      let workspace = Workspace::mock()
        .tiling_direction(TilingDirection::from_direction(&direction))
        .tiling_containers(
          windows.iter().cloned().map(Into::into).collect(),
        )
        .call();
      let monitor =
        Monitor::mock().workspaces(vec![workspace.clone()]).call();
      attach_container(
        &monitor.into(),
        &state.root_container.clone().into(),
        None,
      )?;
      let source = windows[source_index].clone();
      set_focused_descendant(&source.clone().into(), None);
      join_with(source.clone().into(), &direction, &mut state)?;
      let split = source
        .parent()
        .context("Missing group.")?
        .as_split()
        .cloned()
        .context("Not a split.")?;
      assert_eq!(workspace.child_count(), 2);
      assert_eq!(split.child_count(), 2);
      assert_eq!(
        windows[target_index].parent(),
        Some(split.clone().into())
      );
      assert_eq!(windows[2].parent(), Some(workspace.clone().into()));
      assert_eq!(split.children()[0].id(), windows[0].id());
      assert!(source.has_focus(None));
      set_tiling_layout(
        source.into(),
        &mut state,
        &TilingLayout::Accordion,
      )?;
      assert_eq!(split.tiling_layout(), TilingLayout::Accordion);
      assert_eq!(workspace.tiling_layout(), TilingLayout::Tiles);
    }
    Ok(())
  }

  /// Checks ancestor traversal and failure without a directional neighbor.
  #[test]
  fn join_with_nested_neighbor_and_boundary() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let source = TilingWindow::mock().call();
    let other = TilingWindow::mock().call();
    let target = TilingWindow::mock().call();
    let old_split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![source.clone().into(), other.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![old_split.into(), target.clone().into()])
      .call();
    let monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    attach_container(
      &monitor.into(),
      &state.root_container.clone().into(),
      None,
    )?;
    join_with(source.clone().into(), &Direction::Right, &mut state)?;
    assert_eq!(source.parent(), target.parent());
    assert_ne!(source.parent(), other.parent());
    let parent = target.parent();
    assert!(join_with(
      target.clone().into(),
      &Direction::Right,
      &mut state
    )
    .is_err());
    assert_eq!(target.parent(), parent);
    Ok(())
  }

  /// Checks an existing accordion subtree survives joining from a
  /// singleton split.
  #[test]
  fn join_with_preserves_target_subtree() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let source = TilingWindow::mock().call();
    let first = TilingWindow::mock().call();
    let second = TilingWindow::mock().call();
    let old_split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![source.clone().into()])
      .call();
    let target = SplitContainer::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![first.clone().into(), second.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        old_split.clone().into(),
        target.clone().into(),
      ])
      .call();
    let monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    attach_container(
      &monitor.into(),
      &state.root_container.clone().into(),
      None,
    )?;
    set_focused_descendant(&second.clone().into(), None);
    join_with(source.clone().into(), &Direction::Right, &mut state)?;
    assert!(old_split.is_detached());
    assert_eq!(source.parent(), target.parent());
    assert_eq!(target.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(target.child_count(), 2);
    assert!(second.has_focus(None));
    assert_eq!(workspace.child_count(), 1);
    assert!(workspace
      .tiling_children()
      .all(|child| child.tiling_size().is_finite()));
    Ok(())
  }

  /// Checks unsupported subjects and floating siblings do not alter the
  /// tree.
  #[test]
  fn join_with_rejects_non_tiling_and_skips_floating() -> anyhow::Result<()>
  {
    use crate::models::NonTilingWindow;
    let (_event_loop, mut state) = mock_wm_state()?;
    let source = TilingWindow::mock().call();
    let floating = NonTilingWindow::mock().call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![source.clone().into()])
      .non_tiling_windows(vec![floating.clone()])
      .call();
    assert!(
      join_with(floating.into(), &Direction::Left, &mut state).is_err()
    );
    assert!(join_with(
      workspace.clone().into(),
      &Direction::Left,
      &mut state
    )
    .is_err());
    assert!(join_with(
      source.clone().into(),
      &Direction::Right,
      &mut state
    )
    .is_err());
    assert_eq!(workspace.child_count(), 2);
    assert_eq!(source.parent(), Some(workspace.into()));
    Ok(())
  }
}
