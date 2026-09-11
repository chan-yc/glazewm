param(
  [string]$CliPath = "$PSScriptRoot\..\..\target\debug\glazewm-cli.exe",
  [Parameter(Mandatory = $true)]
  [string]$WorkspaceId,
  [int]$Padding = 30
)

$ErrorActionPreference = 'Stop'

if (-not ('AccordionNativeProbe' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AccordionNativeProbe {
  [StructLayout(LayoutKind.Sequential)]
  public struct Bounds { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll", SetLastError = true)]
  [return: MarshalAs(UnmanagedType.Bool)]
  public static extern bool GetWindowRect(IntPtr window, out Bounds bounds);
}
'@
}

# Invokes IPC and rejects failed commands before inspecting their data.
function Invoke-Wm {
  param([string[]]$Arguments)
  $response = & $CliPath @Arguments | ConvertFrom-Json
  if ($LASTEXITCODE -ne 0 -or -not $response.success) {
    throw "IPC failed: $($response.error)"
  }
  return $response.data
}

# Gets the explicitly selected workspace without relying on native focus.
function Get-TestWorkspace {
  $workspace = (Invoke-Wm @('query', 'workspaces')).workspaces |
    Where-Object id -eq $WorkspaceId
  if (-not $workspace) { throw 'Workspace not found.' }
  return $workspace
}

$before = Get-TestWorkspace
$children = @($before.children)
if ($children.Count -ne 2 -or @($children | Where-Object { $_.state.type -ne 'tiling' }).Count) {
  throw 'Select a workspace with exactly two direct tiled windows.'
}
$originalLayout = if ($before.tilingDirection -eq 'horizontal') { 'h_' } else { 'v_' }
$originalLayout += $before.tilingLayout

try {
  foreach ($description in @('h_accordion', 'v_accordion')) {
    $null = Invoke-Wm @('command', '--id', $WorkspaceId, 'layout', $description)
    $current = Get-TestWorkspace
    if ($current.tilingLayout -ne 'accordion') { throw 'Layout was not applied.' }
    if ($description -eq 'h_accordion') {
      if ($current.tilingDirection -ne 'horizontal' -or
          $current.children[0].width -ne ($current.width - $Padding) -or
          $current.children[1].x -ne ($current.x + $Padding)) {
        throw 'Horizontal accordion bounds mismatch.'
      }
    } else {
      if ($current.tilingDirection -ne 'vertical' -or
          $current.children[0].height -ne ($current.height - $Padding) -or
          $current.children[1].y -ne ($current.y + $Padding)) {
        throw 'Vertical accordion bounds mismatch.'
      }
    }
    $firstBounds = New-Object AccordionNativeProbe+Bounds
    $secondBounds = New-Object AccordionNativeProbe+Bounds
    if (-not [AccordionNativeProbe]::GetWindowRect([IntPtr]$current.children[0].handle, [ref]$firstBounds) -or
        -not [AccordionNativeProbe]::GetWindowRect([IntPtr]$current.children[1].handle, [ref]$secondBounds)) {
      throw 'Failed to read native window rectangles.'
    }
    $overlapWidth = [Math]::Min($firstBounds.Right, $secondBounds.Right) - [Math]::Max($firstBounds.Left, $secondBounds.Left)
    $overlapHeight = [Math]::Min($firstBounds.Bottom, $secondBounds.Bottom) - [Math]::Max($firstBounds.Top, $secondBounds.Top)
    if ($overlapWidth -le 0 -or $overlapHeight -le 0) {
      throw 'Native windows do not overlap.'
    }
    Write-Output "${description}: overlapping bounds verified."
  }

  $null = Invoke-Wm @('command', '--id', $children[0].id, 'layout', '--root', 'tiles', 'accordion')
  if ((Get-TestWorkspace).tilingLayout -ne 'tiles') { throw 'First cycle did not select tiles.' }
  $null = Invoke-Wm @('command', '--id', $children[0].id, 'layout', '--root', 'tiles', 'accordion')
  if ((Get-TestWorkspace).tilingLayout -ne 'accordion') { throw 'Second cycle did not select accordion.' }
  Write-Output 'Root targeting and layout cycling verified.'
} finally {
  $null = Invoke-Wm @('command', '--id', $WorkspaceId, 'layout', $originalLayout)
}

$after = Get-TestWorkspace
if (($after.children.tilingSize -join ',') -ne ($before.children.tilingSize -join ',')) {
  throw 'Stored tile proportions changed.'
}
Write-Output 'Original layout and tile proportions restored.'