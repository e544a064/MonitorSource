#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
	if std::env::args().any(|argument| argument == "--setup") {
		if let Err(error) = monitor_source::setup::run() {
			report_error(format!("Could not open the setup window:\n\n{error:#}"));
		}
		return;
	}

	monitor_source::auto_switch::start_watcher();

	if let Err(error) = monitor_source::tray::run() {
		report_error(format!("Could not start Monitor Source:\n\n{error:#}"));
	}
}

fn report_error(message: String) {
	#[cfg(windows)]
	monitor_source::wide::message_box_error("Monitor Source", &message);

	#[cfg(not(windows))]
	eprintln!("{message}");
}
