# Monitor Source

A tiny Windows and Linux tray app for switching monitor inputs over DDC/CI
(VCP code `0x60`, "Input Select"). It is written entirely in Rust; no C/C++
code or helper executable is needed.

## AI use full disclosure

This is 100% agentic code that I never read. I was working, I wanted to switch
inputs on my monitor and THE BUTTON BROKE!!! So yeah, I fired up my favourite
agent and told it to get me a solution working real quick. This is not a
project I had, this is just a fix to a problem that happened to me.

Then, once I started, I tought I might as well do it entirely. So this program
is not just a dropdown to select input sources (how the "project" started), it
can now be automated depending on the presence of a USB device, so you can have
the effect of an expensive KVM switch with a cheap USB-only switch.

## Behaviour

- Starting the app does nothing except put a monitor icon in the notification
  area. There is no main window, and on Windows there is no console window.
- Clicking the icon (left or right) enumerates the attached displays and shows
  a menu. Each DDC/CI-capable monitor is a group title, followed by its input
  sources as menu items. The current input is check-marked.
- Selecting an input sends the DDC/CI `Input Select` command to that monitor.
- **Setup Auto Switch...** opens a small window for configuring USB-triggered
  input switching.
- **Rescan** rebuilds the menu, and **Exit** removes the tray icon and quits.

The monitor and input list is rebuilt on every click, so monitors that were
plugged in or removed are picked up without restarting the app.

Monitors whose capability string reports the supported inputs show those
inputs (plus the current input if the monitor omitted it). If a monitor cannot
report its list, the app falls back to the common inputs (VGA, DVI,
DisplayPort 1/2, HDMI 1/2, USB-C). Monitors that do not answer the `0x60`
DDC/CI request are left out of the menu.

## Requirements

- Windows 10/11, or Linux with the `i2c-dev` kernel module and a
  StatusNotifierItem-compatible tray.
- DDC/CI enabled in each monitor's on-screen menu (some monitors ship with it
  disabled).
- A connection that carries DDC/CI. Most DisplayPort, HDMI and USB-C
  connections do; some KVMs, adapters and docks block it.
- On Linux, read/write access to the monitor's `/dev/i2c-*` device. Most
  distributions put these devices in the `i2c` group; add your user to it or
  install a udev rule, then log out and back in.

On Linux, make sure the i2c-dev module is loaded and your user has access:

```text
sudo modprobe i2c-dev
sudo usermod -aG i2c "$USER"
```

If your distribution does not use an `i2c` group, a udev rule such as the
following works as well:

```text
SUBSYSTEM=="i2c-dev", MODE="0660", GROUP="i2c"
```

## Build and run

Windows:

```text
cargo build --release
target\release\monitor-source.exe
```

Linux:

```text
cargo build --release
./target/release/monitor-source
```

Double-click the executable, or launch it from a shortcut. To quit, click the
tray icon and choose **Exit**.

To start it automatically with Windows, put a shortcut to
`monitor-source.exe` in `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`.
On Linux, create an autostart entry in `~/.config/autostart/` (the exact desktop
file varies by desktop environment).

## Linux AppImage

Tagged releases also include `monitor-source-linux-x64.AppImage`:

```text
chmod +x monitor-source-linux-x64.AppImage
./monitor-source-linux-x64.AppImage
```

If your distribution does not have FUSE/libfuse2 installed, use:

```text
./monitor-source-linux-x64.AppImage --appimage-extract-and-run
```

The AppImage runs outside a sandbox, so it uses the same `/dev/i2c-*`
permissions as the plain binary. It contains the icon and desktop entry, so
optional AppImage integration tools can add it to the application menu.

To build one locally, download `appimagetool` from the
[AppImage releases](https://github.com/AppImage/appimagetool/releases), then:

```text
APPIMAGETOOL=/path/to/appimagetool.AppImage \
  bash packaging/build-appimage.sh target/release/monitor-source \
  monitor-source-linux-x64.AppImage
```

The release workflow builds the AppImage automatically on Linux.

## Auto switching

Choose **Setup Auto Switch...** from the tray menu to open the setup window.
Select one connected USB device, check the monitors that should follow it, and
click **OK**. The app writes `auto-switch.json` next to the executable (or next
to the `.AppImage` when running as an AppImage) and starts watching USB
connections. You can also open the window directly with `monitor-source --setup`.

When the registered USB device goes from disconnected to connected, every
checked monitor is switched to the input that was current when the setup was
saved. If the device is already connected when the app starts, unplug and
replug it to trigger the switch.

The saved file looks like this:

```json
{
  "usb_device": {
    "vendor_id": 4660,
    "product_id": 22136,
    "serial_number": "ABC123",
    "manufacturer": null,
    "product": "Example USB device"
  },
  "monitors": [
    {
      "id": "winapi:Generic PnP Monitor:MAG342CQRV",
      "name": "MAG342CQRV",
      "input_source": 17,
      "input_name": "HDMI 1",
      "index": 0
    }
  ]
}
```

USB devices are matched by vendor ID, product ID, and serial number when the
device reports one. If it has no serial number, any device with the same
vendor/product pair will trigger the switch. Errors and switch results are
appended to `auto-switch.log` next to the configuration file.

## Diagnostics

To list monitors and their reported input sources from a terminal, without
starting the tray UI:

```text
cargo run --example list_monitors
```

Example output:

```text
Monitor 1: MAG342CQRV
  DisplayPort 1    0x0F
  HDMI 1           0x11 (current)
  HDMI 2           0x12
```

## Implementation notes

- On Windows, [`windows-sys`](https://crates.io/crates/windows-sys) provides the
  Win32 bindings for the tray icon, popup menu and message loop.
- On Linux, [`ksni`](https://crates.io/crates/ksni) provides a pure-Rust
  StatusNotifierItem/DBusMenu tray. No GTK, Qt, libappindicator or libudev is
  required.
- [`ddc-hi`](https://crates.io/crates/ddc-hi) with its `ddc-winapi` backend
  handles Windows monitors; [`ddc-i2c`](https://crates.io/crates/ddc-i2c)
  talks to Linux `/dev/i2c-*` devices directly.
- The tray icon is drawn in code, so there are no asset files.
- [`nusb`](https://crates.io/crates/nusb) provides pure-Rust USB enumeration
  and hotplug notifications for the auto-switch feature.
- [`eframe`/`egui`](https://crates.io/crates/eframe) provides the setup window.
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
- On Linux, access to `/dev/i2c-*` is normally root-only unless the `i2c` group
  or a udev rule grants your user access. Also, a StatusNotifierItem host is
  needed: KDE Plasma and Xfce work directly; GNOME needs an AppIndicator
  extension.
- Auto switching triggers only on a disconnected-to-connected transition. A
  device that is already connected when the app starts does not trigger until
  it is unplugged and reconnected.
- The auto-switch JSON must be writable next to the executable/AppImage. This
  may fail in system-wide read-only install locations.
- USB devices without a serial number can only be distinguished by
  vendor/product ID, so plugging in another identical device also triggers the
  switch.
- Two monitors with the same model are distinguished only by the numbers
  prefixed to their group titles.
- The app does not prevent multiple instances. If it is launched twice, two
  tray icons appear.
