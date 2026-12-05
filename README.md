<p align="center">
  <img src="docs/icon.png" alt="Volty logo" width="96">
</p>

<h1 align="center">Volty</h1>

<p align="center">Volty monitors peripheral batteries in the Windows system tray and on Linux desktops.</p>

<p align="center">
  <a href="https://apps.microsoft.com/detail/9np6xlpqmd7b">
    <img src="https://get.microsoft.com/images/en-us%20dark.svg" alt="Get Volty from Microsoft Store" width="200">
  </a>
</p>

<p align="center">
  <a href="docs/device-support.md#tested-devices">Check your device model</a> ·
  <a href="https://github.com/polterbytes/volty-rs/releases/latest">Download for Windows</a> ·
  <a href="https://polterbytes.github.io/volty-rs/">Documentation</a>
</p>

<p align="center">
  <a href="https://github.com/polterbytes/volty-rs/releases/latest"><img src="https://img.shields.io/github/v/release/polterbytes/volty-rs" alt="Latest release"></a>
  <a href="https://github.com/polterbytes/volty-rs/actions/workflows/ci.yml"><img src="https://github.com/polterbytes/volty-rs/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license"></a>
</p>

![Volty preview showing three tray icon styles, a low battery alert, and the battery history dashboard](docs/hero.png)

Volty monitors supported mice, headsets, gamepads, and other peripherals. On
Windows, the tray icon shows the lowest monitored battery level by default,
or you can pin the device you care about most.

The native Windows tray app is optimized to stay small. Volty 0.17.0 used
**about 4 MiB of private RAM** in the tray on one Windows PC. The history
dashboard loads WebView2 on demand, and its processes exit when you close it.
See the [memory measurements](docs/diagnostics.md#memory-footprint).

- **Hover** over the tray icon for each device’s charge and estimated time remaining, when available.
- **Left-click** to open the battery history dashboard and see how quickly your devices drain.
- **Right-click** to choose which devices to monitor, change the tray display, or configure alerts.
- **Get a Windows notification** at 20%, 10%, and 5% by default.

Battery readings and history stay on your PC.

## Install

Before installing, [check your exact model and connection type](docs/device-support.md#tested-devices).

### Windows

Volty supports **Windows 10 version 2004 (build 19041) or later and Windows 11**
on x64 PCs.

- **Microsoft Store** handles installation and updates. [Get Volty](https://apps.microsoft.com/detail/9np6xlpqmd7b)
- **Standalone** runs without an installer. Download the `Volty-v*-x86_64-pc-windows-msvc.exe` release asset and open it. [Latest release](https://github.com/polterbytes/volty-rs/releases/latest)

The standalone EXE requires the x64 Microsoft Visual C++ Redistributable.
Other apps and games often install it, so it may already be on your PC.
On a fresh Windows install, you may need to install it yourself. [Microsoft Visual C++ Redistributable downloads](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)

If the tray icon is hidden, open **Show hidden icons** on the Windows taskbar.
The WinGet community package is [pending approval](https://github.com/microsoft/winget-pkgs/pull/484253).

### Linux beta

The Linux desktop beta targets Ubuntu 24.04 LTS on amd64. Run `volty status`
to check which devices report a battery on your system, or `volty tray` to
start recording history and receiving alerts. See the
[Linux installation instructions](docs/installation.md#ubuntu-2404-lts).

## Device support

Volty reads battery levels from supported Logitech devices, other devices that
report battery levels over HID, XInput gamepads, and Bluetooth devices whose
battery readings Windows exposes. Support varies by model and connection type.
See the [tested devices and known limitations](docs/device-support.md).

The **Logitech G502 X PLUS** reports battery percentage and charging status
over both USB and the LIGHTSPEED receiver. Volty uses the mouse's HID++ unit
ID to show both connections as one device with a single battery history.

If a device is missing, make sure it’s on and connected, then right-click the
tray icon and select **Show Advanced Options → Discover Devices Now**. See the
[troubleshooting guide](docs/diagnostics.md) for more help.

## Build from source

On Windows with Rust 1.99 or newer and the x64 MSVC toolchain, run:

```powershell
cargo build --release --package volty-tray --locked
```

The executable is at `target\release\volty.exe`. The
[development guide](docs/development.md) covers workspace checks and hardware
reports. See the [changelog](CHANGELOG.md) for release notes.

Volty is an independent open source project under the [MIT license](LICENSE).

## AI usage disclosure

AI tools have been used to help write code and documentation for Volty.
