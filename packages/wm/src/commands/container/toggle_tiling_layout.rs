use anyhow::Context;
use wm_common::{TilingLayout, WmEvent};

use crate::{
  models::Container,
  traits::{CommonGetters, TilingLayoutGetters},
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
pub fn set_tiling_layout(
  container: Container,
  state: &mut WmState,
  tiling_layout: &TilingLayout,
) -> anyhow::Result<()> {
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
  state.emit_event(WmEvent::TilingLayoutChanged {
    direction_container: direction_container.to_dto()?,
    new_tiling_layout: tiling_layout.clone(),
  });

  Ok(())
}
