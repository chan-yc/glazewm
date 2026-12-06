use anyhow::Context;
use wm_common::{LayoutDescription, TilingLayout, WmEvent};

use crate::{
  models::Container,
  traits::{CommonGetters, TilingDirectionGetters, TilingLayoutGetters},
  wm_state::WmState,
};

/// Toggles the target directional container between tiles and accordion.
pub fn toggle_tiling_layout(
  container: Container,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let direction_container = container
    .direction_container()
    .context("No direction container.")?;
  let new_layout = match direction_container.tiling_layout() {
    TilingLayout::Tiles => TilingLayout::Accordion,
    TilingLayout::Accordion => TilingLayout::Tiles,
  };

  set_tiling_layout(container, state, &new_layout)
}

/// Sets the layout algorithm of the target directional container.
#[allow(clippy::needless_pass_by_value)]
pub fn set_tiling_layout(
  container: Container,
  state: &mut WmState,
  tiling_layout: &TilingLayout,
) -> anyhow::Result<()> {
  anyhow::ensure!(
    !container.is_non_tiling_window(),
    "The window is non-tiling."
  );
  let direction_container = container
    .direction_container()
    .context("No direction container.")?;
  if direction_container.tiling_layout() == *tiling_layout {
    return Ok(());
  }

  direction_container.set_tiling_layout(tiling_layout.clone());
  state
    .pending_sync
    .queue_containers_to_redraw(direction_container.tiling_children());
  if let Some(workspace) = direction_container.workspace() {
    state.pending_sync.queue_workspace_to_reorder(workspace);
  }
  state.emit_event(WmEvent::TilingLayoutChanged {
    direction_container: direction_container.to_dto()?,
    new_tiling_layout: tiling_layout.clone(),
  });

  Ok(())
}

/// Applies the first description that differs from the current layout.
pub fn apply_layout(
  container: Container,
  state: &mut WmState,
  root: bool,
  layouts: &[LayoutDescription],
) -> anyhow::Result<()> {
  let container = if root {
    container.workspace().context("No workspace.")?.into()
  } else {
    anyhow::ensure!(
      !container.is_non_tiling_window(),
      "The window is non-tiling."
    );
    container
  };
  let target = container
    .direction_container()
    .context("No direction container.")?;
  let current = (target.tiling_layout(), target.tiling_direction());
  let resolved = layouts
    .iter()
    .map(|description| description.resolve(&current.0, &current.1))
    .find(|resolved| *resolved != current)
    .unwrap_or(current.clone());

  // Update direction before emitting so a combined change reports the
  // new layout in both event payloads.
  if resolved.1 != current.1 {
    target.set_tiling_direction(resolved.1.clone());
  }
  set_tiling_layout(container, state, &resolved.0)?;
  if resolved.1 != current.1 {
    state
      .pending_sync
      .queue_containers_to_redraw(target.tiling_children());
    state.emit_event(WmEvent::TilingDirectionChanged {
      direction_container: target.to_dto()?,
      new_tiling_direction: resolved.1,
    });
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use wm_common::TilingDirection;

  use super::*;
  use crate::{
    models::{Monitor, SplitContainer, TilingWindow, Workspace},
    test_utils::mock_wm_state,
    traits::TilingSizeGetters,
  };

  /// Checks in-place orientation changes, cycling, and root targeting.
  #[test]
  fn accordion_layout_changes_existing_container() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let window = TilingWindow::mock().call();
    let sibling = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_containers(vec![
        window.clone().into(),
        sibling.clone().into(),
      ])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![split.clone().into()])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    window.set_tiling_size(0.3);
    sibling.set_tiling_size(0.7);

    apply_layout(
      window.clone().into(),
      &mut state,
      false,
      &[LayoutDescription::VAccordion],
    )?;
    assert_eq!(
      window.parent().map(|parent| parent.id()),
      Some(split.id())
    );
    assert_eq!(split.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(split.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_layout(), TilingLayout::Tiles);

    for expected in [TilingLayout::Tiles, TilingLayout::Accordion] {
      apply_layout(
        window.clone().into(),
        &mut state,
        false,
        &[LayoutDescription::Tiles, LayoutDescription::Accordion],
      )?;
      assert_eq!(split.tiling_layout(), expected);
    }
    assert_eq!(window.tiling_size(), 0.3);
    assert_eq!(sibling.tiling_size(), 0.7);
    apply_layout(
      window.into(),
      &mut state,
      true,
      &[LayoutDescription::HAccordion],
    )?;
    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(split.tiling_direction(), TilingDirection::Vertical);
    assert!(!state.pending_sync.workspaces_to_reorder().is_empty());
    Ok(())
  }
}
