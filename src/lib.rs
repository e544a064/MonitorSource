//! Monitor Source: a small tray app for switching DDC/CI monitor inputs.

pub mod auto_switch;
pub mod ddc;
pub mod setup;

#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod wide;

#[cfg(target_os = "linux")]
#[path = "tray_linux.rs"]
pub mod tray;

mod icon;
