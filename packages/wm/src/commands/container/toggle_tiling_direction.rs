use anyhow::Context;
use wm_common::{TilingDirection, TilingLayout, WmEvent};

use super::{
  flatten_child_split_containers, flatten_split_container,
  wrap_in_split_container,
};
use crate::{
  models::{Container, DirectionContainer, SplitContainer, TilingWindow},
  traits::{CommonGetters, TilingDirectionGetters, TilingLayoutGetters},
  user_config::UserConfig,
  wm_state::WmState,
};

pub fn toggle_tiling_direction(
  container: Container,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let direction_container = match container {
    Container::TilingWindow(tiling_window) => {
      toggle_window_direction(tiling_window, config)
    }
    Container::Workspace(workspace) => {
      workspace
        .set_tiling_direction(workspace.tiling_direction().inverse());

      Ok(workspace.into())
    }
    // Can only toggle tiling direction from a tiling window or workspace.
    _ => return Ok(()),
  }?;

  state.emit_event(WmEvent::TilingDirectionChanged {
    direction_container: direction_container.to_dto()?,
    new_tiling_direction: direction_container.tiling_direction(),
  });

  Ok(())
}

fn toggle_window_direction(
  tiling_window: TilingWindow,
  config: &UserConfig,
) -> anyhow::Result<DirectionContainer> {
  let parent = tiling_window
    .direction_container()
    .context("No direction container.")?;

  // If the window is an only child, change its workspace direction,
  // keep a one-window accordion, or flatten a redundant tiles split.
  if tiling_window.tiling_siblings().count() == 0 {
    return match parent {
      DirectionContainer::Workspace(workspace) => {
        workspace
          .set_tiling_direction(workspace.tiling_direction().inverse());

        Ok(workspace.into())
      }
      DirectionContainer::Split(split_container) => {
        if split_container.tiling_layout() == TilingLayout::Accordion {
          if split_container
            .parent()
            .is_some_and(|parent| parent.tiling_children().count() == 1)
          {
            let parent = split_container.parent().context("No parent.")?;
            flatten_child_split_containers(&parent)?;
            let direction_parent = tiling_window
              .direction_container()
              .context("No direction container.")?;
            direction_parent.set_tiling_direction(
              direction_parent.tiling_direction().inverse(),
            );
            return Ok(direction_parent);
          }

          // Keep the one-window group beside its tiled siblings.
          split_container.set_tiling_direction(
            split_container.tiling_direction().inverse(),
          );
          return Ok(split_container.into());
        }

        flatten_split_container(split_container.clone())?;

        tiling_window
          .direction_container()
          .context("No direction container.")
      }
    };
  }

  // Create a new split container to wrap the window.
  let split_container = SplitContainer::new(
    parent.tiling_direction().inverse(),
    config.value.gaps.clone(),
  );

  wrap_in_split_container(
    &split_container,
    &parent.into(),
    &[tiling_window.into()],
  )?;

  Ok(split_container.into())
}

pub fn set_tiling_direction(
  container: Container,
  state: &mut WmState,
  config: &UserConfig,
  tiling_direction: &TilingDirection,
) -> anyhow::Result<()> {
  let direction_container = container
    .direction_container()
    .context("No direction container.")?;

  if direction_container.tiling_direction() == *tiling_direction {
    Ok(())
  } else {
    toggle_tiling_direction(container, state, config)
  }
}

#[cfg(test)]
mod tests {
  use wm_common::{ParsedConfig, TilingDirection, TilingLayout};

  use super::*;
  use crate::{
    models::{Monitor, SplitContainer, TilingWindow, Workspace},
    test_utils::mock_wm_state,
    user_config::UserConfig,
  };

  /// Inverts a one-window accordion without converting its siblings.
  #[test]
  fn toggle_keeps_accordion_beside_sibling() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config = UserConfig::from_value(ParsedConfig::default());
    let window = TilingWindow::mock().call();
    let sibling = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![split.clone().into(), sibling.into()])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    toggle_tiling_direction(window.into(), &mut state, &config)?;

    assert_eq!(split.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(split.tiling_direction(), TilingDirection::Horizontal);
    assert_eq!(workspace.tiling_layout(), TilingLayout::Tiles);
    assert!(!split.is_detached());
    Ok(())
  }

  /// Promotes a sole one-window accordion and inverts that direction.
  #[test]
  fn toggle_promotes_sole_accordion() -> anyhow::Result<()> {
    let (_event_loop, mut state) = mock_wm_state()?;
    let config = UserConfig::from_value(ParsedConfig::default());
    let window = TilingWindow::mock().call();
    let split = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_layout(TilingLayout::Accordion)
      .tiling_containers(vec![window.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_direction(TilingDirection::Horizontal)
      .tiling_containers(vec![split.into()])
      .call();
    let _monitor =
      Monitor::mock().workspaces(vec![workspace.clone()]).call();

    toggle_tiling_direction(window.into(), &mut state, &config)?;

    assert_eq!(workspace.tiling_layout(), TilingLayout::Accordion);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Horizontal);
    assert!(workspace.children()[0].is_tiling_window());
    Ok(())
  }
}
