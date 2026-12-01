# Volty UI Style Sheet

Rules for agents working on Volty’s GPUI front end. Version 1.

## How to use this document

- MUST and MUST NOT are hard rules. A change that breaks one should be rejected. SHOULD is the default. Deviate only with a reason written in the PR description.
- The hex values below were read from screenshots of the current build. If the codebase already has a theme module, that module is the source of truth for values and this document is the source of truth for rules. Reconcile them using a single palette.
- Views MUST NOT hardcode colors, sizes, durations, or copy strings. Use or add a token.
- If a request conflicts with a rule here, say so and ask.

## 1. Principles

1. Data first. Chrome recedes. The chart and the numbers are the brightest things on screen.
2. One meaning per visual channel. A color, shape, or position means exactly one thing everywhere in the app.
3. Measured and inferred values look different. Never draw an interpolated or inferred value the same way as a measured one.
4. Answer how much is left, how long it will last, and what changed.
5. Keep the UI calm by default. Emphasize exceptions such as low battery and stale data.

## 2. Tokens

### 2.1 Surfaces and text

| Token | Value | Use |
| --- | --- | --- |
| `bg` | `#0F141C` | Window and chart plot backgrounds |
| `surface-1` | `#161C26` | Sidebar and header |
| `surface-2` | `#1A212C` | Cards and panels |
| `surface-3` | `#222B38` | Selected or hovered cards and pressed controls |
| `border` | `#2A3342` | 1 px card and control borders |
| `grid` | White at 6% alpha | Chart gridlines and midnight lines |
| `text-primary` | `#E6EBF2` | Values, titles, and active labels |
| `text-secondary` | `#9AA7B8` | Labels, axis text, and state text |
| `text-tertiary` | `#7D8A9C` | Hints and disabled text only |

All text MUST meet 4.5:1 contrast against its surface, including axis labels and state text. Verify new combinations with a contrast checker.

### 2.2 Device identity colors

Identity color identifies the device.

| Slot | Value | Current device |
| --- | --- | --- |
| 1 | `#3FC8E4` (cyan) | G502 X PLUS |
| 2 | `#5FD4A0` (green) | Studio headset |
| 3 | `#A5A3F5` (lavender) | Game controller |
| 4 | `#F28FB5` (pink) | Next device |
| 5 | `#B5D96A` (lime) | Next device |

- Assign colors by slot and store the assignment with the device so it keeps its color when other devices are hidden or removed.
- Identity colors MUST NOT be amber, orange, or red. These colors are reserved for state.
- Identity colors MUST NOT be used for states. Cyan identifies a device, as does green.

### 2.3 State colors

| Token | Value | Meaning |
| --- | --- | --- |
| `state-online` | `#B8C6D6` | Online segment in Device activity |
| `state-offline` | `#4A5D73` | Offline segment and offline bands |
| `state-unknown` | `bg` + 1 px border | No data |
| `state-charging` | `#E8B84B` (amber) | Charging bands, segments, bolt icon, and state text |
| `state-warning` | `#F0883E` (orange) | At or below the alert threshold, or stale data |
| `state-critical` | `#F2625A` (red) | Below the critical threshold (5%) |

The current build uses amber for both charging and the alert line. Use amber for charging and use `state-warning` and `state-critical` for alert thresholds.

### 2.4 Type

| Token | Size / weight | Use |
| --- | --- | --- |
| `title` | 28 / 700 | Focused device name |
| `heading` | 18 / 700 | Panel titles such as Battery trend and Readings |
| `stat` | 22 / 600 | Stat card values |
| `body` | 13 / 400 | Default text |
| `label` | 12 / 500 | Card labels, legend, and axis text |
| `caption` | 11 / 400 | Footnotes and sub-lines |

- Every number that updates or is compared MUST use tabular numerals via the `tnum` font feature. This covers percentages, durations, timestamps, and row counts.
- Use at most two weights per panel.
- Avoid all caps and italics for emphasis.

### 2.5 Spacing, radius, stroke

- Use only the spacing scale of 4, 8, 12, 16, 24, and 32 px.
- Use a radius of 6 px for controls, 8 px for cards and panels, and 999 px for pills.
- Use 1 px borders and gridlines, 2 px focused-device lines, and 1.5 px other lines. Snap 1 px strokes to half-pixel offsets.
- Use 16 px panel padding, 16 px between panels, and 8 px between controls.

### 2.6 Motion

| Token | Duration | Easing | Use |
| --- | --- | --- | --- |
| `motion-fast` | 120 ms | ease-out | Hover, press, tooltip |
| `motion-base` | 200 ms | ease-in-out | Selection, toggles, progress bars |
| `motion-chart` | 280 ms | ease-in-out | Range change, series show/hide |

- Animate state changes only. Avoid looping or decorative animation.
- Hover and crosshair movement MUST NOT animate. They follow the pointer exactly.
- Set all durations to 0 when OS reduced motion is enabled.

## 3. Writing values

| Thing | Format | Example |
| --- | --- | --- |
| Rate | %/day only | 7.2%/day |
| Duration | Two largest units | 7d 4h, 3h 20m, 45m |
| Absolute time | Day, short month, 24 h clock | 8 Dec, 23:55 |
| Relative time | N min ago, with absolute time in a tooltip | 1 min ago |
| Battery | Integer, no space | 52% |
| Missing value | Em dash | — |
| Counts | Thousands separator only above 9,999 | 1194 rows |

- Use sentence case everywhere. Labels are nouns (“Time remaining”). Buttons are verbs or short nouns (“Export CSV”).
- Attach a scope to every count, such as “480 readings (G502)” or “1194 rows (visible devices)”.
- Include the denominator for durations that depend on the range, such as “3d 8h of 7d”.

## 4. Layout

- Use a 48 px header, a fixed 216 px sidebar, and fluid content. Stack the focused-device header, stat cards, Battery trend, and Readings in that order.
- Place stat cards in three equal columns in one panel with 1 px dividers.
- Give Battery trend the available height. Readings collapses to a one-line header.
- The minimum supported window is 960 × 640 px. Below that, collapse the sidebar to icons. Keep the chart at least 480 px wide.

## 5. Components

### 5.1 Header and chrome

- Use Battery history, Manage data, and Settings tabs. Give the active tab a 2 px accent underline and `text-primary`.
- Place About, Help, and Logs in a single ⋯ icon button visually separated from the window controls.
- Do not use a label-only “More” button.

### 5.2 Device card (sidebar)

From top to bottom, show the icon, name, and visibility checkbox, then the battery percentage and state, a 4 px progress bar, and the runtime line.

- Use Online, Offline, Charging (with a bolt icon and `state-charging`), or Stale (in `state-warning`) for the state line.
- Use “7d left” while discharging, “Full in ~20m” while charging, and “—” when idle or unknown.
- Use a 1 px border in the selected device’s identity color at 60% alpha and a `surface-3` fill.
- Fill the progress bar with the device’s identity color. At or below the alert threshold, use `state-warning` for the fill and percentage text. At or below 5%, use `state-critical` for both.
- Otherwise, use `text-primary` for the percentage. Within the card, use identity color only on the icon dot, bar, and selection border.
- When the visibility checkbox is off, dim the card to 50% and remove its series with `motion-chart`.
- Show “Select a device to focus it” once on first run, then use tooltips.

### 5.3 Stat cards

Each card has a label, a stat value, and a caption sub-line.

| Device state | Time online | Time remaining | Discharge rate |
| --- | --- | --- | --- |
| Discharging | 3d 8h / of 7d | 7d 4h / Empty around 8 Dec, 23:55 | 7.2%/day / Since 25 Nov, 04:40 |
| Charging | Unchanged | Time to full ~20m | — / Charging |
| Idle, no drain | Unchanged | — / No drain detected | — / No drain detected |
| Not enough data | Unchanged | — / Not enough data yet | — / Needs 2 h of readings |
| Stale | Unchanged | Last known value, dimmed | Last known value, dimmed |

- A card MUST NOT show an unsupported number. If the fit window is under 2 hours or has fewer than 10 readings, show “Not enough data yet”.
- Hovering the Discharge rate card highlights its fit window on the chart and draws the fit line. With Forecast on, the line extends to 0% at the “Empty around” time.
- Label the first stat card’s reading count with the focused device.

### 5.4 Range pills and Forecast

- Use 24h, 7d, 30d, and All. Use an accent fill and `text-primary` for the active pill, bright enough to read at a glance. Use `text-secondary` for inactive pills.
- Use a switch for Forecast, off by default. When on, the forecast line is dashed in the device color, ends at the 0% axis, and carries an “Empty around …” label.
- Show the current non-default Chart view value in the dropdown label, as in “Chart view · Fit”.

### 5.5 Readings panel

- Show the title, scoped row count, and controls in that order. The whole header toggles expansion and shows a chevron. Omit a separate “Expand” button.
- Use a segmented control for Visible devices and Focused device. Only one is active.
- Use a separate Charging only toggle chip that combines with the scope.
- Use right-aligned icon buttons with tooltips for Export CSV and Copy reading. When Copy reading is disabled, show “Select a row” in its tooltip.

## 6. Chart spec

### 6.1 Layers, bottom to top

1. Background and horizontal gridlines at 25% steps.
2. Midnight gridlines with ticks (see section 6.4).
3. Hatched inferred offline bands.
4. Charging band for the focused device only.
5. Alert threshold lines for the focused device only.
6. Series lines with the focused device on top.
7. End dots and end labels in the gutter.
8. Crosshair and tooltip.

Only layers 7 and 8 may be drawn above layer 6.

### 6.2 Series

- Use step interpolation between measured readings.
- Break the line at gaps longer than 3× the device’s median sampling interval and whenever the device is offline.
- Connect pre-charge and post-charge values with a single dashed segment at 40% alpha or leave the gap.
- Skip non-focused samples inside charging windows and omit stray dots.
- Draw a series with no measured change as dashed.
- Draw the focused series at 2 px and 100% alpha and other visible series at 1.5 px and 70% alpha. Omit hidden devices.

### 6.3 Right gutter and end labels

- Reserve a 140 px gutter inside the chart frame. End the plot at the gutter’s start. Labels MUST NOT paint over data.
- Give each visible device an end dot at its latest value and an identity-colored label such as “68% · Studio headset”. Draw a 1 px leader line when the label is displaced by more than 2 px.
- Resolve label overlaps in prepaint.
    1. Sort labels by target y.
    2. In a forward pass, push each label down if it is closer than 18 px to the previous one.
    3. If the last label passes the plot bottom, shift the whole cluster up by the overflow.
    4. In a backward pass, close any gap opened by step 3 while keeping the 18 px minimum.
- Place the gutter collapse/expand control in the chart header and give it a tooltip. It MUST NOT sit inside the plot.

### 6.4 Time axis

- Draw a faint vertical line and 4 px tick at every local midnight. Left-align the date label at the tick.
- Label every 4 h at 24h, daily at 7d, and every 5 days at 30d with a stronger line on Mondays. For All, choose labels automatically with a maximum of 12.
- Label the first and last partial days if each is wider than 48 px.

### 6.5 Bands

- Use `state-charging` at 15% alpha for the charging fill, with solid 2 px left and right edges. Match the fill and edges in the legend swatch.
- Use a diagonal hatch at 10% alpha in `state-offline` for inferred offline spans. Use a flat 8% fill for known offline spans from Device activity.
- Show other devices’ charging windows as 2 × 8 px ticks along the bottom of the plot. Confirm the tick color before implementing this rule. The original wording specifies both amber and device identity color.

### 6.6 Crosshair and tooltip

- Use a 1 px vertical line in `text-secondary` at 60% alpha. Follow the pointer with no animation.
- List visible devices in sidebar order with their identity dot, name, value (— if missing), and state. Clamp the tooltip to the plot and flip it to the left of the cursor near the right edge.
- Highlight the matching time cell in Device activity while hovering.
- When the chart has focus, Left/Right move the crosshair by one reading and Home/End jump to the range ends.

### 6.7 Legend

- Carry identity through the sidebar, end labels, and activity rows. Omit a chart series legend.
- Put one state legend in the Device activity header with Online, Charging, Offline, and Unknown. Explain “Inferred” in a tooltip on the hatch.

### 6.8 Device activity row

- Align rows exactly to the plot’s x range and share its midnight lines.
- Use identity color for the row label’s dot. Use state colors only for segment fills.
- Match the focused row’s charging segment to the charging band in the chart.

## 7. GPUI implementation rules

- Store every token in one `Theme` struct. Read it from app context in views. A literal `rgb(0x…)` or `px(13.)` in a view is a defect unless it is one-off geometry that is unsuitable for a token.
- Implement the chart as a canvas. Compute scales, label positions, overlap adjustments, and dash segments in prepaint, then draw in paint. Cache the result by `(data_revision, bounds, range, visible_set, focused_id, forecast_on)`.
- Keep pointer position in its own entity. `on_mouse_move` updates and notifies only that entity. Mouse movement MUST NOT rebuild paths or rerun label layout.
- Build paths with `PathBuilder`. If the pinned GPUI version lacks dashed strokes, split polylines into dash segments during prepaint and cache them.
- For large series, downsample to a min/max pair per pixel column before building paths. Downsample off the render thread and publish the result as a new `data_revision`.
- Use `with_animation` with motion tokens and give each animation a stable ID so it does not restart on re-render.
- Set `tnum` through font features on every numeric text element and verify font support.
- Make every interactive element focusable with a 2 px accent focus ring at a 2 px offset. Tab order follows reading order.
- Reuse tabs, switches, dropdowns, tooltips, and segmented controls from `gpui-component` where available. Restyle them through the theme.

## 8. Accessibility

- Pair color with a second cue. Use a bolt for charging, hatching for inferred offline time, dashes for idle, and end-label text for device identity.
- Make targets at least 28 × 28 px. Open tooltips on focus and hover.
- Meet 4.5:1 contrast for text and 3:1 for strokes and bar fills against their background.
- Keep Readings available as the accessible text equivalent of the chart. The table MUST stay in sync with the chart’s visible range and scope.

## 9. Do and don’t

| Do | Don’t |
| --- | --- |
| Use state colors for states and identity colors for devices. | Reuse cyan for Online or amber for an alert. |
| Draw inferred data dashed or hatched. | Draw interpolated values as solid measured lines. |
| Put labels in the gutter with leader lines. | Paint labels over the plot. |
| Show — and a reason when data is missing. | Show 0, NaN, or a guessed rate. |
| Scope every count, as in “480 readings (G502)”. | Show bare counts. |
| Animate state changes with tokens. | Animate hover, crosshair, or idle state. |
| Reuse tokens. | Introduce a new color, size, or duration inline. |

## 10. Pull request checklist

Before requesting review, confirm each item and attach a screenshot of the affected screen at 7d with all devices visible.

- [ ] No new literal colors, sizes, durations, or copy appear in views.
- [ ] Text contrast is at least 4.5:1 for every new text/background pair.
- [ ] Numbers use tabular numerals and the formats in section 3.
- [ ] Labels stay clear of plot data at the narrowest supported width and when two devices have nearly equal values.
- [ ] Charging and offline are visible in the chart and Device activity in matching colors.
- [ ] Each stat card was checked in missing, stale, idle, and charging states.
- [ ] A frame-time overlay confirms that mouse movement does not trigger layout or path rebuilds.
- [ ] Keyboard focus is visible and reachable on every new control.
- [ ] Reduced motion disables animation.
