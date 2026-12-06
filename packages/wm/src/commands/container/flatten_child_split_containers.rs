use wm_common::TilingLayout;

use super::flatten_split_container;
use crate::{
  models::{Container, SplitContainer},
  traits::{CommonGetters, TilingDirectionGetters, TilingLayoutGetters},
};

/// Flattens any redundant split containers at the top-level of the given
/// parent container.
///
/// For example:
/// ```ignore,compile_fail
/// H[1 H[V[2, 3]]] -> H[1, 2, 3]
/// H[1 H[2, 3]] -> H[1, 2, 3]
/// H[V[1]] -> V[1]
/// ```
pub fn flatten_child_split_containers(
  parent: &Container,
) -> anyhow::Result<()> {
  if let Ok(parent) = parent.as_direction_container() {
    // Get children that are either tiling windows or split containers.
    let tiling_children = parent
      .children()
      .into_iter()
      .filter(|child| child.is_tiling_window() || child.is_split())
      .collect::<Vec<_>>();

    if tiling_children.len() == 1 {
      // Handle case where the parent is a split container and has a
      // single split container child.
      if let Some(split_child) = tiling_children[0].as_split() {
        let direction = split_child.tiling_direction();
        let child_layout = split_child.tiling_layout();
        // A leftover one-child tiles split must not turn an accordion
        // parent back into tiles. An accordion child still promotes.
        if child_layout == TilingLayout::Accordion
          || parent.tiling_layout() != TilingLayout::Accordion
        {
          parent.set_tiling_layout(child_layout);
        }
        flatten_split_container(split_child.clone())?;
        parent.set_tiling_direction(direction);
      }
    } else {
      let split_children = tiling_children
        .into_iter()
        .filter_map(|child| child.as_split().cloned())
        .collect::<Vec<_>>();

      for split_child in split_children.iter().filter(|split_child| {
        split_child.tiling_direction() == parent.tiling_direction()
          && split_child.tiling_layout() == parent.tiling_layout()
      }) {
        // Additionally flatten redundant top-level split containers in
        // the child.
        if split_child.child_count() == 1 {
          if let Some(split_grandchild) =
            split_child.children()[0].as_split()
          {
            if split_grandchild.tiling_layout()
              == split_child.tiling_layout()
            {
              flatten_split_container(split_grandchild.clone())?;
            }
          }
        }

        flatten_split_container(split_child.clone())?;
      }
    }
  }

  Ok(())
}

/// Unwraps a one-child split that is about to lose its last child.
///
/// An accordion that is its parent's only tiling child is promoted, so
/// the parent keeps that layout. Every other one-child split is unwrapped
/// without copying its layout onto siblings.
pub fn unwrap_singleton_split(
  split: SplitContainer,
) -> anyhow::Result<()> {
  if split.tiling_layout() == TilingLayout::Accordion {
    if let Some(parent) = split.parent() {
      if parent.tiling_children().count() == 1 {
        return flatten_child_split_containers(&parent);
      }
    }
  }

  flatten_split_container(split)
}

/// Drops a redundant one-child tiles split before its window is moved.
///
/// A one-child accordion is promoted when it is the parent's only tiling
/// child. When the parent has other tiling children, the accordion stays
/// attached so the group is not discarded by a move that does not happen
/// and the siblings do not become an accordion.
pub fn release_singleton_split(
  split: &SplitContainer,
) -> anyhow::Result<()> {
  if split.child_count() != 1 || split.is_detached() {
    return Ok(());
  }

  if split.tiling_layout() == TilingLayout::Accordion {
    if let Some(parent) = split.parent() {
      if parent.tiling_children().count() == 1 {
        flatten_child_split_containers(&parent)?;
      }
    }
    return Ok(());
  }

  flatten_split_container(split.clone())
}

#[cfg(test)]
mod tests {
  use wm_common::{TilingDirection, TilingLayout};

  use super::*;
  use crate::{
    models::{SplitContainer, TilingWindow, Workspace},
    traits::{CommonGetters, TilingDirectionGetters, TilingLayoutGetters},
  };

  /// Checks that flattening transfers an explicit accordion layout.
  #[test]
  fn flatten_preserves_accordion_layout() -> anyhow::Result<()> {
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![TilingWindow::mock().call().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![split.into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into())?;

    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert!(workspace.children()[0].is_tiling_window());

    Ok(())
  }

  /// Checks that flattening does not invert a matching orientation.
  #[test]
  fn accordion_flatten_preserves_matching_direction() -> anyhow::Result<()>
  {
    let split = SplitContainer::mock()
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![TilingWindow::mock().call().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![split.into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into())?;

    assert_eq!(workspace.tiling_direction(), TilingDirection::Horizontal);
    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    Ok(())
  }

  /// Promotes a one-window accordion when it is the only tiled child.
  #[test]
  fn unwrap_promotes_sole_accordion() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![split.clone().into()])
      .call();

    unwrap_singleton_split(split)?;

    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.children()[0].id(), window.id());
    Ok(())
  }

  /// Keeps a one-window accordion when tiled siblings would change layout.
  #[test]
  fn release_keeps_accordion_beside_sibling() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let sibling = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![split.clone().into(), sibling.into()])
      .call();

    release_singleton_split(&split)?;

    assert!(!split.is_detached());
    assert_eq!(split.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_layout(), TilingLayout::Tiles);
    Ok(())
  }

  /// Keeps an accordion when its last child is a one-window tiles split.
  #[test]
  fn flatten_keeps_accordion_around_tiles_split() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let tiles = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![tiles.into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into())?;

    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.children()[0].id(), window.id());
    Ok(())
  }

  /// Inverts a sole tiles split onto a tiles parent.
  #[test]
  fn flatten_inverts_sole_tiles_split() -> anyhow::Result<()> {
    let window = TilingWindow::mock().call();
    let tiles = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![tiles.into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into())?;

    assert_eq!(workspace.tiling_layout(), TilingLayout::Tiles);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Vertical);
    assert_eq!(workspace.children()[0].id(), window.id());
    Ok(())
  }
}
