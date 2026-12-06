#![warn(clippy::all, clippy::pedantic)]
#![allow(clippy::missing_errors_doc)]

use std::fmt::Write;

use anyhow::{bail, Context};
use regex::RegexBuilder;
use wm_common::{
  join_command_line, AppCommand, ClientResponseData, ContainerDto,
  MonitorDto,
};
use wm_ipc_client::IpcClient;

pub async fn start(args: Vec<String>) -> anyhow::Result<()> {
  let list_monitors = matches!(
    AppCommand::parse_with_default(&args),
    AppCommand::ListMonitors
  );
  let mut client = IpcClient::connect().await?;

  let message = if list_monitors {
    "query monitors".to_string()
  } else {
    join_command_line(&args[1..])
  };
  client
    .send(&message)
    .await
    .context("Failed to send command to IPC server.")?;

  let client_response = client
    .client_response(&message)
    .await
    .context("Failed to receive response from IPC server.")?;

  if list_monitors {
    if !client_response.success {
      bail!(
        "{}",
        client_response
          .error
          .as_deref()
          .unwrap_or("Monitor query failed.")
      );
    }
    let Some(ClientResponseData::Monitors(data)) = client_response.data
    else {
      bail!("Expected a monitor query response.");
    };
    let monitors = data
      .monitors
      .into_iter()
      .map(|container| match container {
        ContainerDto::Monitor(monitor) => Ok(monitor),
        _ => bail!("Monitor query returned a non-monitor container."),
      })
      .collect::<anyhow::Result<Vec<_>>>()?;
    print!("{}", format_monitors(&monitors)?);
    return Ok(());
  }

  match client_response.data {
    // For event subscriptions, omit the initial response message and
    // continuously output subsequent event messages.
    Some(ClientResponseData::EventSubscribe(data)) => loop {
      let event_subscription = client
        .event_subscription(&data.subscription_id)
        .await
        .context("Failed to receive response from IPC server.")?;

      println!("{}", serde_json::to_string(&event_subscription)?);
    },
    // For all other messages, output and exit when the first response
    // message is received.
    _ => {
      println!("{}", serde_json::to_string(&client_response)?);
    }
  }

  Ok(())
}

/// Formats monitors with copyable YAML selectors and duplicate-name
/// warnings.
fn format_monitors(monitors: &[MonitorDto]) -> anyhow::Result<String> {
  if monitors.is_empty() {
    return Ok("No active monitors.\n".into());
  }
  let mut monitors = monitors.iter().collect::<Vec<_>>();
  monitors.sort_by_key(|monitor| (monitor.x, monitor.y));
  let mut output = String::from("Monitors (zero-based, left to right):\n");

  for (index, monitor) in monitors.iter().enumerate() {
    let role = if monitor.is_primary { " [main]" } else { "" };
    let name = monitor
      .friendly_name
      .as_deref()
      .filter(|name| !name.is_empty());
    let label = name
      .map(serde_json::to_string)
      .transpose()?
      .unwrap_or_else(|| "(friendly name unavailable)".into());
    writeln!(output, "\n{index}{role}: {label}")?;
    writeln!(
      output,
      "  Device: {}",
      serde_json::to_string(&monitor.device_name)?
    )?;
    writeln!(
      output,
      "  Display: {} x {} at ({}, {}), DPI {}",
      monitor.width, monitor.height, monitor.x, monitor.y, monitor.dpi
    )?;
    writeln!(output, "  Index binding: bind_to_monitor: {index}")?;
    if monitor.is_primary {
      writeln!(output, "  Role binding:  bind_to_monitor: main")?;
    } else if monitors.len() == 2
      && monitors.iter().any(|monitor| monitor.is_primary)
    {
      writeln!(output, "  Role binding:  bind_to_monitor: secondary")?;
    }
    if let Some(name) = name {
      let pattern = format!("^{}$", regex::escape(name));
      writeln!(
        output,
        "  Name binding:  bind_to_monitor: {}",
        serde_json::to_string(&pattern)?
      )?;
      let matcher =
        RegexBuilder::new(&pattern).case_insensitive(true).build()?;
      let matching_indices = monitors
        .iter()
        .enumerate()
        .filter(|(_, monitor)| {
          monitor
            .friendly_name
            .as_deref()
            .is_some_and(|name| matcher.is_match(name))
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
      if let Some(first) = matching_indices
        .first()
        .filter(|_| matching_indices.len() > 1)
      {
        writeln!(output, "  Note: this name matches {} monitors; the name binding selects index {first}.", matching_indices.len())?;
      }
    } else {
      writeln!(
        output,
        "  Name binding:  unavailable; use an index or system role."
      )?;
    }
  }
  writeln!(output, "\nUse an ordered list for fallbacks, e.g. bind_to_monitor: [\"monitor-pattern\", main].")?;
  writeln!(output, "For JSON output: glazewm query monitors")?;
  Ok(output)
}

#[cfg(test)]
mod tests {
  use super::*;

  /// Creates a monitor DTO with only the metadata relevant to formatting.
  fn monitor(
    name: Option<&str>,
    x: i32,
    primary: bool,
  ) -> anyhow::Result<MonitorDto> {
    Ok(serde_json::from_value(serde_json::json!({
      "id": "00000000-0000-0000-0000-000000000000",
      "parentId": null, "children": [], "childFocusOrder": [], "hasFocus": false,
      "width": 2560, "height": 1440, "x": x, "y": 0,
      "dpi": 96, "scaleFactor": 1.0, "handle": null,
      "deviceName": "\\\\.\\DISPLAY1", "friendlyName": name,
      "isPrimary": primary, "devicePath": null, "hardwareId": null,
      "workingRect": {"left": x, "top": 0, "right": x + 2560, "bottom": 1440}
    }))?)
  }

  /// Lists duplicate patterns, missing names, and zero-based display
  /// order.
  #[test]
  fn lists_monitor_selectors() -> anyhow::Result<()> {
    let output = format_monitors(&[
      monitor(Some("DELL P2725D"), 4480, false)?,
      monitor(None, 0, true)?,
      monitor(Some("DELL P2725D"), 1920, false)?,
    ])?;
    assert!(output.contains("0 [main]: (friendly name unavailable)"));
    assert!(output.contains("1: \"DELL P2725D\""));
    assert!(output.contains("bind_to_monitor: \"^DELL P2725D$\""));
    assert!(output.contains(
      "name matches 2 monitors; the name binding selects index 1"
    ));
    assert!(!output.contains("bind_to_monitor: secondary"));
    assert_eq!(format_monitors(&[])?, "No active monitors.\n");
    Ok(())
  }

  /// Emits JSON-quoted YAML patterns that match literal monitor names.
  #[test]
  fn escapes_monitor_name_patterns() -> anyhow::Result<()> {
    let name = "Dell (27)+ [4K] \"Pro\"";
    let output = format_monitors(&[
      monitor(None, 0, true)?,
      monitor(Some(name), 1920, false)?,
    ])?;
    assert!(output.contains("bind_to_monitor: secondary"));
    let line = output
      .lines()
      .find(|line| line.contains("Name binding:  bind_to_monitor:"))
      .context("Missing name binding.")?;
    let quoted = line
      .split_once("bind_to_monitor: ")
      .context("Missing selector.")?
      .1;
    let pattern: String = serde_json::from_str(quoted)?;
    assert!(regex::Regex::new(&pattern)?.is_match(name));
    assert!(!regex::Regex::new(&pattern)?.is_match("Dell 27 4K Pro"));
    Ok(())
  }
}
