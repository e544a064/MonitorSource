#![windows_subsystem = "windows"]

fn main() {
	if let Err(error) = monitor_source::tray::run() {
		monitor_source::wide::message_box_error(
			"Monitor Source",
			&format!("Could not start Monitor Source:\n\n{error:#}"),
		);
	}
}
