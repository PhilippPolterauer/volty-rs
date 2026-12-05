# Volty

<p align="center" class="volty-logo">
  <img src="icon.png" alt="Volty-RS logo" width="220">
</p>

Volty monitors peripheral batteries on Windows and Linux. The Windows tray supports HID devices and
XInput gamepads, written in Rust. It reads supported Logitech HID++, standard
HID battery reports, coarse XInput battery levels, and Bluetooth battery data
when Windows exposes a supported source. Bluetooth is enabled in the default
tray build; validated examples and limitations are listed in the device guide.

The [Linux desktop beta](installation.md#ubuntu-2404-lts) reads peripheral
batteries from UPower, BlueZ, kernel power supplies, and Logitech HID++.
The CLI shows the source for each reading. The desktop tray adds local
history, low-battery notifications, and an HTML dashboard.

Volty is a hobby project with limited hardware validation. Device support and
battery readings are best-effort; Volty is not production-ready and is not
affiliated with Logitech.

![Volty battery tray tooltip, light-theme right-click menu, and low-battery alert](hero.png)

## Start here

- [Install the latest release](installation.md)
- [See tested devices and support limits](device-support.md)
- [Configure Volty](configuration.md)
- [Troubleshoot or report a device](diagnostics.md)

## At a glance

- Windows 10/11, 64-bit x86; standalone executable, no installer.
- The native Rust tray app used **about 4 MiB of private RAM** in a Windows
  measurement of Volty 0.17.0. The dashboard loads WebView2 only when opened,
  and its processes exit when the window closes.
  See [memory footprint](diagnostics.md#memory-footprint).
- Theme-aware battery tray icon and menu, per-device monitoring, configurable
  low-battery alerts, estimated time remaining, and local history.
- Left-click the tray icon to open the responsive battery-history dashboard in
  a native WebView2 window, with a browser fallback; right-click for device
  stats and other actions.
- Hardware captures can be inspected and replayed locally; Volty never uploads
  diagnostics automatically.
- The default build monitors HID devices, XInput gamepads, and Bluetooth
  devices when Windows exposes a supported battery source.

## Battery history dashboard

The summary-first dashboard shows tracked devices, data points, online status,
and per-device battery level, estimated remaining time, drain rate, and history
charts. Filter the view by device or search for a device name or identity. Its
colors follow the Windows light or dark appearance. Open it by left-clicking the
tray icon or run `volty dashboard`; see
[dashboard options and details](diagnostics.md#battery-history-dashboard).
Dashboard data stays on your device.

<div class="dashboard-theme-preview">
  <img class="dashboard-theme-light" src="dashboard-light.png" alt="Volty battery-history dashboard with synthetic demo data in light theme, showing summary cards, filters, battery levels, drain rates, and history charts">
  <img class="dashboard-theme-dark" src="dashboard.png" alt="Volty battery-history dashboard with synthetic demo data in dark theme, showing summary cards, filters, battery levels, drain rates, and history charts">
</div>

## Technical reference

For project architecture, protocol support, and development information, see
the [technical reference](architecture.md) and its related pages in the sidebar.

Get the executable from the
[latest GitHub release](https://github.com/polterbytes/volty-rs/releases/latest).
For project changes, see the
[changelog](https://github.com/polterbytes/volty-rs/blob/main/CHANGELOG.md).

## AI usage disclosure

AI tools have been used to help write code and documentation for Volty.
