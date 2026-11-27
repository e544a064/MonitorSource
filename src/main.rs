#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
	if let Err(error) = monitor_source::tray::run() {
		let message = format!("Could not start Monitor Source:\n\n{error:#}");

		#[cfg(windows)]
		monitor_source::wide::message_box_error("Monitor Source", &message);

		#[cfg(not(windows))]
		eprintln!("{message}");
	}
}
