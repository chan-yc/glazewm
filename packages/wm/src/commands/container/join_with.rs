use anyhow::{bail, Context};
use wm_common::{TilingDirection, WmEvent};
use wm_platform::Direction;

use super::{
  attach_container, detach_container, flatten_child_split_containers,
  release_singleton_split, set_focused_descendant,
  wrap_in_split_container,
};
use crate::{
  models::{Container, SplitContainer},
  traits::{CommonGetters, TilingDirectionGetters, TilingSizeGetters},
  wm_state::WmState,
};

/// Groups a tiling window with the nearest tiled neighbor in one
/// direction.
///
/// The search starts at the window and walks ancestors until a parent on
/// that axis has a tiled sibling in the requested direction. The neighbor
/// may be a window or a split. Single-child wrappers left by the edit are
/// removed. Does not cross workspace boundaries or change the currently
/// focused window.
#[allow(clippy::needless_pass_by_value)]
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
        let outer_size = target.tiling_size();
        let donor = container
          .parent()
          .and_then(|parent| parent.as_split().cloned());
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
        restore_neighbor_slot(&split, outer_size);
        if let Some(donor) = donor {
          release_singleton_split(&donor)?;
        }
        flatten_join_wrappers(&container)?;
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

fn restore_neighbor_slot(split: &SplitContainer, outer_size: f32) {
  let siblings = split.tiling_siblings().collect::<Vec<_>>();
  let sibling_sizes = siblings
    .iter()
    .map(TilingSizeGetters::tiling_size)
    .collect::<Vec<_>>();
  let (group_size, restored) =
    restored_sizes(split.tiling_size(), outer_size, &sibling_sizes);
  split.set_tiling_size(group_size);
  for (sibling, size) in siblings.iter().zip(restored) {
    sibling.set_tiling_size(size);
  }
}

/// Returns the group size and sibling sizes after the group gives back
/// the space it gained from detach.
///
/// Siblings receive a share of that space in proportion to their current
/// size, including a sibling that is already at the minimum.
fn restored_sizes(
  group: f32,
  outer: f32,
  siblings: &[f32],
) -> (f32, Vec<f32>) {
  if siblings.is_empty() {
    return (group, Vec::new());
  }
  let donated = group - outer;
  let total: f32 = siblings.iter().sum();
  if donated <= f32::EPSILON || total <= f32::EPSILON {
    return (group, siblings.to_vec());
  }
  let restored = siblings
    .iter()
    .map(|size| size + (size / total) * donated)
    .collect();
  (outer, restored)
}

fn flatten_join_wrappers(container: &Container) -> anyhow::Result<()> {
  for ancestor in container.ancestors() {
    if ancestor.as_monitor().is_some() || ancestor.as_root().is_some() {
      break;
    }

    let is_workspace = ancestor.is_workspace();
    flatten_child_split_containers(&ancestor)?;
    if is_workspace {
      break;
    }
  }

  Ok(())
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

  #[test]
  fn minimum_sibling_receives_the_restored_space() {
    let (group, siblings) = restored_sizes(0.99, 0.49, &[0.01]);
    assert!((group - 0.49).abs() < 0.001);
    assert!((siblings[0] - 0.51).abs() < 0.001);
  }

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
      let neighbor_size = windows[target_index].tiling_size();
      let outside_size = windows[2].tiling_size() + source.tiling_size();
      set_focused_descendant(&source.clone().into(), None);
      join_with(source.clone().into(), &direction, &mut state)?;
      let split = source
        .parent()
        .context("Missing group.")?
        .as_split()
        .cloned()
        .context("Not a split.")?;
      assert_eq!(workspace.child_count(), 2);
      assert_eq!(
        split.tiling_direction(),
        TilingDirection::from_direction(&direction).inverse()
      );
      assert!((split.tiling_size() - neighbor_size).abs() < 0.001);
      assert!((windows[2].tiling_size() - outside_size).abs() < 0.001);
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
    join_with(source.clone().into(), &Direction::Right, &mut state)?;
    assert!(old_split.is_detached());
    assert_eq!(other.parent(), Some(workspace.clone().into()));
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
    assert_eq!(workspace.child_count(), 2);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert!(workspace
      .tiling_children()
      .all(|child| child.tiling_size().is_finite()));
    Ok(())
  }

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

  #[test]
  fn join_with_skips_floating_between_tiling_windows() -> anyhow::Result<()>
  {
    use crate::models::NonTilingWindow;
    let (_event_loop, mut state) = mock_wm_state()?;
    let left = TilingWindow::mock().call();
    let right = TilingWindow::mock().call();
    let outside = TilingWindow::mock().call();
    let floating = NonTilingWindow::mock().call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        left.clone().into(),
        right.clone().into(),
        outside.clone().into(),
      ])
      .call();
    attach_container(
      &floating.clone().into(),
      &workspace.clone().into(),
      Some(1),
    )?;
    let monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    attach_container(
      &monitor.into(),
      &state.root_container.clone().into(),
      None,
    )?;

    join_with(left.clone().into(), &Direction::Right, &mut state)?;

    let group = left.parent().context("Missing group.")?;
    assert!(group.as_split().is_some());
    assert_eq!(right.parent(), Some(group));
    assert_eq!(floating.parent(), Some(workspace.clone().into()));
    assert_eq!(outside.parent(), Some(workspace.into()));
    Ok(())
  }

  #[test]
  fn repeated_join_does_not_nest_single_child_wrappers(
  ) -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let first = TilingWindow::mock().call();
    let second = TilingWindow::mock().call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![first.clone().into(), second.clone().into()])
      .call();
    let monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    attach_container(
      &monitor.into(),
      &state.root_container.clone().into(),
      None,
    )?;

    join_with(first.clone().into(), &Direction::Down, &mut state)?;
    assert_eq!(first.parent(), second.parent());
    assert_eq!(
      first
        .direction_container()
        .context("No direction container.")?
        .tiling_direction(),
      TilingDirection::Horizontal
    );
    assert!(workspace.descendants().all(|container| {
      container
        .as_split()
        .is_none_or(|split| split.child_count() != 1)
    }));

    join_with(first.clone().into(), &Direction::Right, &mut state)?;
    assert_eq!(first.parent(), second.parent());
    assert_eq!(
      first
        .direction_container()
        .context("No direction container.")?
        .tiling_direction(),
      TilingDirection::Vertical
    );
    assert!(workspace.descendants().all(|container| {
      container
        .as_split()
        .is_none_or(|split| split.child_count() != 1)
    }));
    Ok(())
  }
}
