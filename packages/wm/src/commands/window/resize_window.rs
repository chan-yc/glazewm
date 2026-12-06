use wm_platform::LengthValue;

use super::set_window_size;
use crate::{
  models::WindowContainer,
  traits::{CommonGetters, PositionGetters, TilingSizeGetters},
  wm_state::WmState,
};

/// Resizes a window by the given width and height deltas.
///
/// For a tiling window, the delta is applied to the container that owns
/// the resized edge. That can be an ancestor split. The current length and
/// sibling gap count come from that container, so accordion padding on the
/// window does not change the ancestor's tile proportion.
#[allow(clippy::needless_pass_by_value)]
pub fn resize_window(
  window: &WindowContainer,
  width_delta: Option<LengthValue>,
  height_delta: Option<LengthValue>,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let target_width = width_delta
    .as_ref()
    .map(|delta| length_after_delta(window, delta, true))
    .transpose()?
    .flatten();
  let target_height = height_delta
    .as_ref()
    .map(|delta| length_after_delta(window, delta, false))
    .transpose()?
    .flatten();

  set_window_size(
    window.clone(),
    target_width.map(LengthValue::from_px),
    target_height.map(LengthValue::from_px),
    state,
  )?;

  Ok(())
}

/// Adds `delta` to the length of the container that will store the new
/// tiling size.
///
/// Returns `None` when the axis has no tiled ancestor to resize.
fn length_after_delta(
  window: &WindowContainer,
  delta: &LengthValue,
  is_width: bool,
) -> anyhow::Result<Option<i32>> {
  let (available, current) = if let Ok(tiling_window) =
    window.as_tiling_container()
  {
    let Some(target) = tiling_window.container_to_resize(is_width)? else {
      return Ok(None);
    };
    let Some(parent) = target.parent() else {
      return Ok(None);
    };
    let parent_rect = parent.to_rect()?;
    let target_rect = target.to_rect()?;
    let (horizontal_gap, vertical_gap) = target.inner_gaps()?;

    #[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
    let sibling_count = target.tiling_siblings().count() as i32;
    if is_width {
      (
        parent_rect.width() - horizontal_gap * sibling_count,
        target_rect.width(),
      )
    } else {
      (
        parent_rect.height() - vertical_gap * sibling_count,
        target_rect.height(),
      )
    }
  } else {
    let Some(parent) = window.parent() else {
      return Ok(None);
    };
    let parent_rect = parent.to_rect()?;
    let window_rect = window.to_rect()?;
    if is_width {
      (parent_rect.width(), window_rect.width())
    } else {
      (parent_rect.height(), window_rect.height())
    }
  };

  Ok(Some(current + delta.to_px(available, None)))
}

#[cfg(test)]
mod tests {
  use wm_common::{TilingDirection, TilingLayout};
  use wm_platform::LengthValue;

  use super::*;
  use crate::{
    models::{Monitor, SplitContainer, TilingWindow, Workspace},
    test_utils::mock_wm_state,
    traits::TilingSizeGetters,
  };

  /// Checks that a width nudge uses the tiled column, not accordion
  /// padding.
  #[test]
  fn resize_uses_tiled_ancestor_slot() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let top_left = TilingWindow::mock().call();
    let top_right = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![top_left.clone().into(), top_right.into()])
      .call();
    let below = TilingWindow::mock().call();
    let column = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![accordion.into(), below.into()])
      .call();
    let beside = TilingWindow::mock().call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        column.clone().into(),
        beside.clone().into(),
      ])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    let before = column.tiling_size();
    resize_window(
      &top_left.clone().into(),
      Some(LengthValue::from_px(0)),
      None,
      &mut state,
    )?;
    assert!((column.tiling_size() - before).abs() < 0.001);

    let slot_width = column.to_rect()?.width();
    let parent_width = column.parent().unwrap().to_rect()?.width();
    resize_window(
      &top_left.into(),
      Some(LengthValue::from_px(10)),
      None,
      &mut state,
    )?;
    #[allow(clippy::cast_precision_loss)]
    let expected = (slot_width + 10) as f32 / parent_width as f32;
    assert!((column.tiling_size() - expected).abs() < 0.002);

    let beside_before = beside.tiling_size();
    resize_window(
      &beside.clone().into(),
      Some(LengthValue::from_px(20)),
      None,
      &mut state,
    )?;
    assert!(beside.tiling_size() > beside_before);
    Ok(())
  }
}
