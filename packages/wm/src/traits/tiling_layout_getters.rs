use ambassador::delegatable_trait;
use wm_common::TilingLayout;

use super::CommonGetters;

/// Accesses the layout algorithm of a directional tiling container.
#[delegatable_trait]
pub trait TilingLayoutGetters: CommonGetters {
  /// Gets the current tiling layout.
  fn tiling_layout(&self) -> TilingLayout;

  /// Sets the current tiling layout.
  fn set_tiling_layout(&self, tiling_layout: TilingLayout);
}

/// Implements `TilingLayoutGetters` for a container with a `tiling_layout`
/// field in its inner `RefCell` value.
#[macro_export]
macro_rules! impl_tiling_layout_getters {
  ($struct_name:ident) => {
    impl TilingLayoutGetters for $struct_name {
      fn tiling_layout(&self) -> TilingLayout {
        self.0.borrow().tiling_layout.clone()
      }

      fn set_tiling_layout(&self, tiling_layout: TilingLayout) {
        self.0.borrow_mut().tiling_layout = tiling_layout;
      }
    }
  };
}
