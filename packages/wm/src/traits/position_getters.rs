use ambassador::delegatable_trait;
use wm_platform::Rect;

#[delegatable_trait]
pub trait PositionGetters {
  fn to_rect(&self) -> anyhow::Result<Rect>;
}

/// Calculates a child's accordion bounds using `AeroSpace`'s edge padding.
pub fn accordion_rect(
  bounds: &Rect,
  direction: &wm_common::TilingDirection,
  index: usize,
  count: usize,
  focused_index: usize,
  padding: i32,
) -> Rect {
  let (leading, trailing) = if count <= 1 {
    (0, 0)
  } else if index == 0 {
    (0, 1)
  } else if index == count - 1 {
    (1, 0)
  } else if index.checked_add(1) == Some(focused_index) {
    (0, 2)
  } else if focused_index.checked_add(1) == Some(index) {
    (2, 0)
  } else {
    (1, 1)
  };
  let horizontal = *direction == wm_common::TilingDirection::Horizontal;
  let extent = if horizontal {
    bounds.width()
  } else {
    bounds.height()
  };
  let padding = padding.max(0).min((extent - 1).max(0) / 2);
  let offset = leading * padding;
  let size = (extent - (leading + trailing) * padding).max(1);
  if horizontal {
    Rect::from_xy(bounds.x() + offset, bounds.y(), size, bounds.height())
  } else {
    Rect::from_xy(bounds.x(), bounds.y() + offset, bounds.width(), size)
  }
}

/// Implements the `PositionGetters` trait for tiling containers that can
/// be resized. This is used by `SplitContainer` and `TilingWindow`.
///
/// Expects that the struct has a wrapping `RefCell` containing a struct
/// with an `id` and a `parent` field.
#[macro_export]
macro_rules! impl_position_getters_as_resizable {
  ($struct_name:ident) => {
    impl PositionGetters for $struct_name {
      fn to_rect(&self) -> anyhow::Result<Rect> {
        let parent = self
          .parent()
          .and_then(|parent| parent.as_direction_container().ok())
          .context("Parent does not have a tiling direction.")?;

        let parent_rect = parent.to_rect()?;

        if $crate::traits::TilingLayoutGetters::tiling_layout(&parent)
          == wm_common::TilingLayout::Accordion
        {
          let tiling_children =
            parent.tiling_children().collect::<Vec<_>>();
          let index = tiling_children
            .iter()
            .position(|child| child.id() == self.id())
            .context("Container is not a tiling child of its parent.")?;
          let focused_id = parent
            .child_focus_order()
            .find_map(|child| child.as_tiling_container().ok())
            .map(|child| child.id());
          let focused_index = tiling_children
            .iter()
            .position(|child| Some(child.id()) == focused_id)
            .unwrap_or(index);
          let padding =
            self.accordion_padding(&parent.tiling_direction())?;

          return Ok($crate::traits::accordion_rect(
            &parent_rect,
            &parent.tiling_direction(),
            index,
            tiling_children.len(),
            focused_index,
            padding,
          ));
        }

        let (horizontal_gap, vertical_gap) = self.inner_gaps()?;
        let inner_gap = match parent.tiling_direction() {
          TilingDirection::Vertical => vertical_gap,
          TilingDirection::Horizontal => horizontal_gap,
        };

        #[allow(
          clippy::cast_precision_loss,
          clippy::cast_possible_truncation,
          clippy::cast_possible_wrap
        )]
        let (width, height) = match parent.tiling_direction() {
          TilingDirection::Vertical => {
            let available_height = parent_rect.height()
              - inner_gap * self.tiling_siblings().count() as i32;

            let height =
              (self.tiling_size() * available_height as f32) as i32;

            (parent_rect.width(), height)
          }
          TilingDirection::Horizontal => {
            let available_width = parent_rect.width()
              - inner_gap * self.tiling_siblings().count() as i32;

            let width =
              (available_width as f32 * self.tiling_size()).round() as i32;

            (width, parent_rect.height())
          }
        };

        let (x, y) = {
          let mut prev_siblings = self
            .prev_siblings()
            .filter_map(|sibling| sibling.as_tiling_container().ok());

          match prev_siblings.next() {
            None => (parent_rect.x(), parent_rect.y()),
            Some(sibling) => {
              let sibling_rect = sibling.to_rect()?;

              match parent.tiling_direction() {
                TilingDirection::Vertical => (
                  parent_rect.x(),
                  sibling_rect.y() + sibling_rect.height() + inner_gap,
                ),
                TilingDirection::Horizontal => (
                  sibling_rect.x() + sibling_rect.width() + inner_gap,
                  parent_rect.y(),
                ),
              }
            }
          }
        };

        Ok(Rect::from_xy(x, y, width, height))
      }
    }
  };
}

#[cfg(test)]
mod tests {
  use wm_common::TilingDirection;

  use super::*;

  /// Checks edge and adjacent-child padding against the reference
  /// algorithm.
  #[test]
  fn accordion_padding() {
    let bounds = Rect::from_xy(10, 20, 600, 400);
    for (index, offset, width) in [
      (0, 0, 570),
      (1, 0, 540),
      (2, 30, 540),
      (3, 60, 540),
      (4, 30, 570),
    ] {
      let rect = accordion_rect(
        &bounds,
        &TilingDirection::Horizontal,
        index,
        5,
        2,
        30,
      );
      assert_eq!(
        (rect.x(), rect.y(), rect.width(), rect.height()),
        (10 + offset, 20, width, 400)
      );
    }
  }

  /// Checks vertical, singleton, zero-padding, and constrained layouts.
  #[test]
  fn accordion_bounds() {
    let bounds = Rect::from_xy(10, 20, 600, 400);
    let rect =
      accordion_rect(&bounds, &TilingDirection::Vertical, 1, 3, 1, 30);
    assert_eq!(
      (rect.x(), rect.y(), rect.width(), rect.height()),
      (10, 50, 600, 340)
    );
    for (count, padding) in [(1, 30), (3, 0)] {
      let rect = accordion_rect(
        &bounds,
        &TilingDirection::Horizontal,
        0,
        count,
        0,
        padding,
      );
      assert_eq!(rect.width(), bounds.width());
    }
    let rect = accordion_rect(
      &Rect::from_xy(0, 0, 10, 10),
      &TilingDirection::Horizontal,
      1,
      3,
      1,
      i32::MAX,
    );
    assert!(rect.width() > 0);
    assert!(rect.x() + rect.width() <= 10);
  }

  /// Checks MRU geometry through real container getters and tile
  /// restoration.
  #[test]
  fn accordion_mru_geometry_and_tile_restoration() -> anyhow::Result<()> {
    use wm_common::TilingLayout;

    use crate::{
      commands::container::set_focused_descendant,
      models::{Monitor, TilingWindow, Workspace},
      traits::TilingLayoutGetters,
    };
    let windows = (0..5)
      .map(|_| TilingWindow::mock().call())
      .collect::<Vec<_>>();
    let workspace = Workspace::mock()
      .tiling_containers(windows.iter().cloned().map(Into::into).collect())
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();
    let before = windows[1].to_rect()?;
    workspace.set_tiling_layout(TilingLayout::Accordion);
    let bounds = workspace.to_rect()?;
    set_focused_descendant(&windows[2].clone().into(), None);
    assert_eq!(windows[1].to_rect()?.x(), bounds.x());
    assert_eq!(windows[3].to_rect()?.x(), bounds.x() + 60);
    set_focused_descendant(&windows[3].clone().into(), None);
    assert_eq!(windows[1].to_rect()?.x(), bounds.x() + 30);
    assert_eq!(windows[2].to_rect()?.x(), bounds.x());
    workspace.set_tiling_layout(TilingLayout::Tiles);
    let after = windows[1].to_rect()?;
    assert_eq!((after.x(), after.width()), (before.x(), before.width()));
    Ok(())
  }
}
