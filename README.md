# Monitor Source

A tiny Windows tray app for switching monitor inputs over DDC/CI (VCP code
`0x60`, "Input Select"). It is written entirely in Rust and calls the Windows
display APIs directly; no C/C++ code, helper executable, or service is needed.

## AI use full disclosure

This is 100% agentic code that I never read. I was working, I wanted to switch
inputs on my monitor and THE BUTTON BROKE!!! So yeah, I fired up my favourite
agent and told it to get me a solution working real quick. This is not a
project I had, this is just a fix to a problem that happened to me.

## Behaviour

- Starting the app does nothing except put a monitor icon in the notification
  area. There is no main window and no console window.
- Clicking the icon (left or right) enumerates the attached displays and shows
  a menu. Every DDC/CI-capable monitor becomes a submenu, and the submenu lists
  that monitor's input sources. The current input is check-marked.
- Selecting an input sends the DDC/CI `Input Select` command to that monitor.
- **Rescan** rebuilds the menu, and **Exit** removes the tray icon and quits.

The monitor and input list is rebuilt on every click, so monitors that were
plugged in or removed are picked up without restarting the app.

Monitors whose capability string reports the supported inputs show those
inputs (plus the current input if the monitor omitted it). If a monitor cannot
report its list, the app falls back to the common inputs (VGA, DVI,
DisplayPort 1/2, HDMI 1/2, USB-C). Monitors that do not answer the `0x60`
DDC/CI request are left out of the menu.

## Requirements

- Windows 10 or Windows 11.
- DDC/CI enabled in each monitor's on-screen menu (some monitors ship with it
  disabled).
- A connection that carries DDC/CI. Most DisplayPort, HDMI and USB-C
  connections do; some KVMs, adapters and docks block it.

## Build and run

```text
cargo build --release
target\release\monitor-source.exe
```

Double-click the executable, or launch it from a shortcut. To quit, click the
tray icon and choose **Exit**.

To start it automatically with Windows, put a shortcut to
`monitor-source.exe` in `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`.

## Diagnostics

To list monitors and their reported input sources from a terminal, without
starting the tray UI:

```text
cargo run --example list_monitors
```

Example output:

```text
Monitor 1: MAG342CQRV - HDMI 1
  DisplayPort 1    0x0F
  HDMI 1           0x11 (current)
  HDMI 2           0x12
```

## Implementation notes

- [`windows-sys`](https://crates.io/crates/windows-sys) provides the Win32
  bindings for the tray icon, popup menu and message loop. The icon is drawn
  in code, so there are no asset files.
- [`ddc-hi`](https://crates.io/crates/ddc-hi) with its `ddc-winapi` backend
  enumerates physical monitors and performs the DDC/CI reads and writes.
- Input sources come from the monitor's MCCS capability string. Vendor-specific
  values are shown as `Input 0xNN`; the monitor's own value names are used when
  it provides them.

## Limitations

- Switching to an input with no active video signal can make the monitor go to
  sleep, after which DDC/CI may no longer reach it until that input is active
  again.
- Some monitors/docks accept the input-switch write but drop the DDC/CI link
  immediately afterwards. The switch still happens; a reported error can be a
  false alarm in that case.
- Two monitors with the same model are distinguished only by the numbers
  prefixed to their menu labels.
- The app does not prevent multiple instances. If it is launched twice, two
  tray icons appear.
