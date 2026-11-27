//! Linux tray using the StatusNotifierItem / DBusMenu protocol.
//!
//! The menu is rebuilt whenever it is about to open, so the monitor list stays
//! fresh. No GTK, Qt, libappindicator, or libudev is required.

use anyhow::Result;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, Disposition, MenuItem, StandardItem};
use ksni::{Icon, Tray};

use crate::{auto_switch, ddc};

struct MonitorTray {
	monitors: Vec<ddc::MonitorEntry>,
	icon: Icon,
	error: Option<String>,
}

impl Tray for MonitorTray {
	const MENU_ON_ACTIVATE: bool = true;

	fn id(&self) -> String {
		"monitor-source".into()
	}

	fn title(&self) -> String {
		"Monitor Source".into()
	}

	fn icon_pixmap(&self) -> Vec<Icon> {
		vec![self.icon.clone()]
	}

	fn tool_tip(&self) -> ksni::ToolTip {
		ksni::ToolTip {
			title: "Monitor Source".into(),
			description: "Switch monitor inputs over DDC/CI".into(),
			icon_pixmap: vec![self.icon.clone()],
			..Default::default()
		}
	}

	fn menu_about_to_show(&mut self) {
		self.monitors = ddc::enumerate();
	}

	fn menu(&self) -> Vec<MenuItem<Self>> {
		let mut items = Vec::new();

		if let Some(error) = &self.error {
			items.push(
				StandardItem {
					label: error.clone(),
					enabled: false,
					disposition: Disposition::Warning,
					..Default::default()
				}
				.into(),
			);
			items.push(MenuItem::Separator);
		}

		if self.monitors.is_empty() {
			items.push(
				StandardItem {
					label: "No DDC/CI monitors found".into(),
					enabled: false,
					..Default::default()
				}
				.into(),
			);
			items.push(
				StandardItem {
					label: "Check i2c-dev and /dev/i2c-* permissions".into(),
					enabled: false,
					disposition: Disposition::Informative,
					..Default::default()
				}
				.into(),
			);
		} else {
			let multiple = self.monitors.len() > 1;
			for (index, monitor) in self.monitors.iter().enumerate() {
				let title = if multiple {
					format!("{}. {}", index + 1, monitor.name)
				} else {
					monitor.name.clone()
				};
				items.push(
					StandardItem {
						label: title,
						enabled: false,
						disposition: Disposition::Informative,
						..Default::default()
					}
					.into(),
				);

				for source in &monitor.sources {
					let value = source.value;
					items.push(
						CheckmarkItem {
							label: source.label.clone(),
							checked: value == monitor.current,
							activate: Box::new(move |tray: &mut Self| {
								match ddc::switch_input(&mut tray.monitors[index], value) {
									Ok(()) => {
										tray.monitors[index].current = value;
										tray.error = None;
									}
									Err(error) => {
										let message =
											format!("Could not switch input: {error:#}");
										eprintln!("monitor-source: {message}");
										tray.error = Some(message);
									}
								}
							}),
							..Default::default()
						}
						.into(),
					);
				}
			}
		}

		items.push(MenuItem::Separator);
		items.push(
			StandardItem {
				label: "Setup Auto Switch...".into(),
				activate: Box::new(|_| {
					if let Err(error) = auto_switch::spawn_setup() {
						eprintln!("monitor-source: could not open setup window: {error:#}");
					}
				}),
				..Default::default()
			}
			.into(),
		);
		items.push(
			StandardItem {
				label: "Rescan".into(),
				activate: Box::new(|tray: &mut Self| {
					tray.monitors = ddc::enumerate();
					tray.error = None;
				}),
				..Default::default()
			}
			.into(),
		);
		items.push(MenuItem::Separator);
		items.push(
			StandardItem {
				label: "Exit".into(),
				activate: Box::new(|_| std::process::exit(0)),
				..Default::default()
			}
			.into(),
		);

		items
	}
}

/// Run the Linux tray and block for the lifetime of the process.
pub fn run() -> Result<()> {
	let tray = MonitorTray {
		monitors: Vec::new(),
		icon: tray_icon(),
		error: None,
	};

	let handle = (
		tray
		. spawn()
		. map_err(|error| anyhow::anyhow!("Could not start the StatusNotifierItem tray: {error}"))?
	);

	// Populate the menu once in the background of the tray service; hosts that
	// do not send the DBusMenu AboutToShow event still get a usable menu.
	let monitors = ddc::enumerate();
	handle.update(|tray: &mut MonitorTray| tray.monitors = monitors);

	loop {
		std::thread::park();
	}
}

#[allow(clippy::chunks_exact_to_as_chunks)]
fn tray_icon() -> Icon {
	let mut bitmap = crate::icon::bitmap();
	// ksni wants ARGB32 in network byte order; the bitmap is RGBA.
	for pixel in bitmap.rgba.chunks_exact_mut(4) {
		pixel.rotate_right(1);
	}
	Icon {
		width: bitmap.width as i32,
		height: bitmap.height as i32,
		data: bitmap.rgba,
	}
}
