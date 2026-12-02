---
name: ui-preview
description: Review Volty's current native GPUI dashboard end to end using disposable fixtures, expanded content, interactive states, and PNG captures. Use for whole-page, navigation, layout, and release visual reviews.
---

# Volty UI preview

Use the Windows checkout that contains [the GPUI dashboard](../../../crates/volty-tray/src/dashboard/gpui_window.rs) and run [the preview launcher](../../../scripts/ui-preview.ps1) from its root in PowerShell 7. Check the launcher and the current page renderers before a full review. Include features added since the last screenshot set.

## Capture the baseline

```powershell
./scripts/ui-preview.ps1 -ScreenshotSet 'target/ui-review/dark'
./scripts/ui-preview.ps1 -ScreenshotSet 'target/ui-review/light' -Theme Light -NoBuild
./scripts/ui-preview.ps1 History -HistoryState readings-expanded -NoBuild
./scripts/ui-preview.ps1 History -HistoryState chart-expanded -Narrow -NoBuild
```

The first command builds the incremental `ui-preview` profile. Rebuild after source edits and use `-NoBuild` for subsequent captures from that build. The set covers the History variants, Manage data, the cleanup confirmation, the four editable Settings sections, invalid Settings, and About. Use `-Screenshot <path> -ClientArea` on a single launch to save its initial state. `-Narrow` uses 700 × 560 logical pixels. `-Size WIDTHxHEIGHT` sets a specific viewport. Capture narrow layouts individually and scroll to review sections below the fold. Use `-Theme System` when reviewing Windows theme integration.

## Expand the interactive states

Each launch starts fresh. Work through each surface in the running fixture, opening one menu or modal at a time and capturing it before moving on. Capture scrolled content when expanded sections extend past the viewport. Include the collapsed or empty counterpart when it changes the layout.

| Surface | Open and review |
| --- | --- |
| Battery history | Expand the device list at `-Size 700x480`, focus a device, and enable device comparisons. Open **Chart view** and inspect its chart options. Show the expanded chart, Forecast with multiple series and its legend, charging bands, thresholds, and the activity timeline. Hover the plot with the inspector readings expanded. Select a time range to expose **Zoom to selection**, **View readings**, and **Clear**. Expand the Readings table and check both device scopes and a selected row with its copy and export controls. Include empty History. |
| Manage data | Select a device to expose **Device details**, monitoring and history recording actions, and **Reset device preferences**. Exercise the inventory filters, sorting, and a search with no results. Open each available deletion review in turn for old readings, inactive devices, a device, and diagnostic files via **Review selected files** and **Delete all…**. Capture impact details and cancel. Check the empty inventory and diagnostics with `Manage -Empty`. |
| Settings | Visit Battery alerts, Appearance & tray, Battery colors, Windows startup, and About. Show the tray selection and live previews on both taskbar styles, and sample the color map at low and high levels. Capture invalid input with `InvalidSettings`, and edit a valid setting then navigate away to expose the **Unsaved settings** dialog. Check the available Save, Discard, and Keep editing actions in the fixture. |
| About | Open the **Inter font license** disclosure and scroll through its contents. |

The launcher restarts the preview for this checkout, so run capture commands sequentially within a checkout. Use a desktop window capture on the running preview for open menus, hover, selection, and scrolled states. If a state is hard to reproduce or needs repeated review, seed it behind a preview-only option that opens the real control and include it in the capture set.

Review the output PNGs for clipped content, readable text, visible focus, and correct expanded state. Share the capture paths with their theme, size, and scenario, and identify any states still outstanding. Use `./scripts/ui-preview.ps1 -Stop` when done, or leave it open for the user's review.

Cleanup and Settings edits use the disposable preview profile. Startup changes and test notifications are simulated. For changes to fixtures or isolation, run `cargo test -p volty-tray --features ui-preview --locked dashboard::preview`. For focused styling work, use the [UI components skill](../ui-components/SKILL.md).
