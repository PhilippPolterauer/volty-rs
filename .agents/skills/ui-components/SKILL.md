---
name: ui-components
description: Build and iterate on lightweight native GPUI component pages for Volty styling, interaction states, and side-by-side design comparisons. Use for focused component work that can run without the full tray app.
---

# Volty UI components

Start a focused component page when a styling change can be reviewed in isolation. Keep its rendering native GPUI so spacing, fonts, focus, and platform behavior reflect the app.

## Choose a preview host

- Use [the existing Controls page](../../../crates/volty-tray/src/dashboard/gpui_window/control_preview.rs) for buttons, device cards, segmented controls, and motion comparisons. Use `Typography` for typography. Both open in the native preview window with fixture state and skip dashboard data loading.
- Build a new component page for a missing family or larger comparison. Give it a dedicated preview entry point and keep the page, state, and fixture data local to the preview. If linking the tray package is the iteration bottleneck, use a small GPUI example or binary that depends only on the shared UI code and its rendering dependencies. It should compile and open without the tray event loop, hardware providers, or history and settings workers. Use the existing native preview host if it gives the required feedback speed.
- Render production components and use the same palette, typography, spacing, icons, and GPUI theme setup. Extract a narrowly scoped shared component when necessary to let the page supply presentation data and callbacks directly. Keep provisional design alternatives in the preview until a choice is made.

## Build the page for fast comparison

- Put related variants and states side by side at the same width. Keep labels short and let the user find each component quickly.
- Use small local fixtures and wire controls to local state. Show applicable rest, selected, disabled, busy, error, and empty states. Let hover, keyboard focus, press, expansion, and dismissal work through the actual control. Open menus, tooltips, and dialogs in the preview when their styling is in scope.
- Check dark and light, a compact width, long labels, and relevant motion. For controls that depend on layout, include a representative container so wrapping, clipping, and alignment are visible.
- Keep the page in a development entry point. Leave production navigation and app services out of the preview wiring.

```powershell
./scripts/ui-preview.ps1 Controls
./scripts/ui-preview.ps1 Controls -Theme Light -Narrow -NoBuild
./scripts/ui-preview.ps1 Typography -NoBuild
```

Use [the launcher](../../../scripts/ui-preview.ps1) from the Windows workspace root. It builds incrementally and opens just the requested preview. Rebuild when source changes and use `-NoBuild` to change the theme, size, or page with the current executable. For a new host, include its exact build and launch command with the change.

Make the styling change in the shared component, compare it in the component page, then check its placement and behavior on the affected production surface with the [UI preview skill](../ui-preview/SKILL.md).
