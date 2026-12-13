use std::cell::Ref;

use ambassador::delegatable_trait;
use anyhow::Context;
use wm_common::{GapsConfig, TilingDirection, TilingLayout};

use super::{CommonGetters, TilingDirectionGetters, TilingLayoutGetters};
use crate::models::{DirectionContainer, TilingContainer};

pub const MIN_TILING_SIZE: f32 = 0.01;

#[delegatable_trait]
pub trait TilingSizeGetters: CommonGetters {
  fn tiling_size(&self) -> f32;

  fn set_tiling_size(&self, tiling_size: f32);

  fn gaps_config(&self) -> Ref<'_, GapsConfig>;

  fn set_gaps_config(&self, gaps_config: GapsConfig);

  /// Gets the horizontal and vertical gaps between windows in pixels.
  fn inner_gaps(&self) -> anyhow::Result<(i32, i32)> {
    let monitor = self.monitor().context("No monitor.")?;
    let monitor_rect = monitor.native_properties().bounds;
    let gaps_config = self.gaps_config();

    let scale_factor = if gaps_config.scale_with_dpi {
      monitor.native_properties().scale_factor
    } else {
      1.
    };

    Ok((
      gaps_config
        .inner_gap
        .to_px(monitor_rect.height(), Some(scale_factor)),
      gaps_config
        .inner_gap
        .to_px(monitor_rect.width(), Some(scale_factor)),
    ))
  }

  /// Gets accordion padding in pixels along the given tiling direction.
  fn accordion_padding(
    &self,
    direction: &TilingDirection,
  ) -> anyhow::Result<i32> {
    let monitor = self.monitor().context("No monitor.")?;
    let monitor_rect = monitor.native_properties().bounds;
    let gaps_config = self.gaps_config();
    let scale_factor = gaps_config
      .scale_with_dpi
      .then_some(monitor.native_properties().scale_factor);
    let reference_length = match direction {
      TilingDirection::Horizontal => monitor_rect.width(),
      TilingDirection::Vertical => monitor_rect.height(),
    };

    Ok(
      gaps_config
        .accordion_padding
        .to_px(reference_length, scale_factor),
    )
  }

  /// Gets the container to resize when resizing a tiling window.
  fn container_to_resize(
    &self,
    is_width_resize: bool,
  ) -> anyhow::Result<Option<TilingContainer>> {
    let resize_direction = if is_width_resize {
      TilingDirection::Horizontal
    } else {
      TilingDirection::Vertical
    };
    let mut child = self.as_tiling_container()?;
    let mut parent = self
      .parent()
      .and_then(|parent| parent.as_direction_container().ok())
      .context("No parent.")?;

    loop {
      if parent.tiling_layout() == TilingLayout::Tiles
        && parent.tiling_direction() == resize_direction
        && child.tiling_siblings().next().is_some()
      {
        return Ok(Some(child));
      }

      child = match parent {
        DirectionContainer::Split(parent) => parent.into(),
        DirectionContainer::Workspace(_) => return Ok(None),
      };
      parent = child
        .parent()
        .and_then(|parent| parent.as_direction_container().ok())
        .context("No parent.")?;
    }
  }
}

/// Implements the `TilingSizeGetters` trait for a given struct.
///
/// Expects that the struct has a wrapping `RefCell` containing a struct
/// with a `tiling_size` field.
#[macro_export]
macro_rules! impl_tiling_size_getters {
  ($struct_name:ident) => {
    impl TilingSizeGetters for $struct_name {
      fn tiling_size(&self) -> f32 {
        self.0.borrow().tiling_size
      }

      fn set_tiling_size(&self, tiling_size: f32) {
        self.0.borrow_mut().tiling_size = tiling_size;
      }

      fn gaps_config(&self) -> Ref<'_, GapsConfig> {
        Ref::map(self.0.borrow(), |inner| &inner.gaps_config)
      }

      fn set_gaps_config(&self, gaps_config: GapsConfig) {
        self.0.borrow_mut().gaps_config = gaps_config;
      }
    }
  };
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{
    models::{SplitContainer, TilingWindow, Workspace},
    traits::CommonGetters,
  };

  /// Checks that resizing skips an accordion and targets its tiled slot.
  #[test]
  fn accordion_resize_uses_tiled_ancestor() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let accordion = SplitContainer::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let sibling = TilingWindow::mock().call();
    let _workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![accordion.clone().into(), sibling.into()])
      .call();

    let resize_target = window.container_to_resize(true)?;
    assert_eq!(
      resize_target.map(|target| target.id()),
      Some(accordion.id())
    );

    Ok(())
  }

  /// Checks that direct split resizing uses its parent's orientation.
  #[test]
  fn split_resize_uses_parent_direction() -> anyhow::Result<()> {
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .call();
    let sibling = TilingWindow::mock().call();
    let _workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![split.clone().into(), sibling.into()])
      .call();

    assert_eq!(
      split.container_to_resize(true)?.map(|target| target.id()),
      Some(split.id())
    );
    assert!(split.container_to_resize(false)?.is_none());
    Ok(())
  }

  /// Checks that an accordion without a tiled ancestor cannot be resized.
  #[test]
  fn accordion_resize_without_tiled_ancestor() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let _workspace = Workspace::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();

    assert!(window.container_to_resize(true)?.is_none());

    Ok(())
  }
}
