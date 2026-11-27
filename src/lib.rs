//! Monitor Source: a small tray app for switching DDC/CI monitor inputs.

pub mod ddc;

#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod wide;

#[cfg(target_os = "linux")]
#[path = "tray_linux.rs"]
pub mod tray;

mod icon;
