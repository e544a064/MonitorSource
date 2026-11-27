//! egui setup window for the USB-triggered auto switch.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;
use nusb::MaybeFuture;

use crate::auto_switch::{self, AutoSwitchConfig, MonitorTarget, UsbDeviceConfig};
use crate::ddc;

struct UsbChoice {
	config: UsbDeviceConfig,
	label: String,
}

struct MonitorChoice {
	id: String,
	name: String,
	current: u16,
	current_name: String,
	index: usize,
	selected: bool,
}

type ScanResult = (anyhow::Result<Vec<UsbChoice>>, Vec<MonitorChoice>);

struct SetupApp {
	usb_devices: Vec<UsbChoice>,
	selected_usb: Option<usize>,
	monitors: Vec<MonitorChoice>,
	pending_config: Option<AutoSwitchConfig>,
	scan: Option<Receiver<ScanResult>>,
	config_location: Option<PathBuf>,
	error: Option<String>,
}

impl SetupApp {
	fn new() -> Self {
		let existing = auto_switch::load_config();
		let config_location = auto_switch::config_path();

		let (sender, receiver) = mpsc::channel();
		std::thread::spawn(move || {
			let usb = list_usb_devices();
			let monitors = load_monitor_choices();
			let _ = sender.send((usb, monitors));
		});

		Self {
			usb_devices: Vec::new(),
			selected_usb: None,
			monitors: Vec::new(),
			pending_config: existing,
			scan: Some(receiver),
			config_location,
			error: None,
		}
	}

	fn refresh_usb(&mut self) {
		let previous = (
			self
			. selected_usb
			. and_then(|index| self.usb_devices.get(index))
			. map(|choice| choice.config.clone())
		);

		match list_usb_devices() {
			Ok(devices) => {
				self.error = None;
				self.usb_devices = devices;
				self.selected_usb = (
					previous
					. as_ref()
					. and_then(|previous| {
						self.usb_devices
						. iter()
						. position(|choice| choice.config.same_device(previous))
					})
				);
			}
			Err(error) => {
				self.error = Some(format!("Could not enumerate USB devices: {error:#}"));
			}
		}
	}

	fn apply_existing_config(&mut self, config: Option<AutoSwitchConfig>) {
		let Some(config) = config else {
			return;
		};

		self.selected_usb = (
			self
			. usb_devices
			. iter()
			. position(|choice| choice.config.same_device(&config.usb_device))
		);

		for monitor in &mut self.monitors {
			monitor.selected = (
				config
				. monitors
				. iter()
				. any(|target| target.id == monitor.id)
			);
		}
	}

	fn selected_usb_label(&self) -> String {
		self.selected_usb
		. and_then(|index| self.usb_devices.get(index))
		. map(|choice| choice.label.clone())
		. unwrap_or_else(|| "Select a USB device".to_string())
	}

	fn save(&mut self, ctx: &egui::Context) -> anyhow::Result<()> {
		let usb = (
			self
			. selected_usb
			. and_then(|index| self.usb_devices.get(index))
			. ok_or_else(|| anyhow::anyhow!("Select a USB device first"))?
		);

		let selected: Vec<&MonitorChoice> = (
			self
			. monitors
			. iter()
			. filter(|monitor| monitor.selected)
			. collect()
		);
		if selected.is_empty() {
			return Err(anyhow::anyhow!("Select at least one monitor"));
		}

		// Refresh the current input readings so the saved values reflect the
		// state at the moment OK was clicked.
		let fresh = ddc::enumerate();
		let targets = (
			selected
			. into_iter()
			. map(|monitor| {
				let fresh_monitor = (
					fresh
					. iter()
					. find(|candidate| candidate.id == monitor.id)
					. or_else(|| {
						let matches: Vec<_> = (
							fresh
							. iter()
							. filter(|candidate| candidate.name == monitor.name)
							. collect()
						);
						if matches.len() == 1 {
							Some(matches[0])
						} else {
							None
						}
					})
				);

				let current = fresh_monitor.map_or(monitor.current, |monitor| monitor.current);
				let current_name = (
					fresh_monitor
					. and_then(|monitor| {
						monitor
						. sources
						. iter()
						. find(|source| source.value == current)
						. map(|source| source.label.clone())
					})
					. unwrap_or_else(|| {
						if current == monitor.current {
							monitor.current_name.clone()
						} else {
							ddc::input_source_name(current)
						}
					})
				);

				MonitorTarget {
					id: monitor.id.clone(),
					name: monitor.name.clone(),
					input_source: current,
					input_name: current_name,
					index: monitor.index,
				}
			})
			.collect()
		);

		let config = AutoSwitchConfig {
			usb_device: usb.config.clone(),
			monitors: targets,
		};
		let path = auto_switch::save_config(&config)?;
		self.config_location = Some(path);
		ctx.send_viewport_cmd(egui::ViewportCommand::Close);
		Ok(())
	}
}

impl eframe::App for SetupApp {
	fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
		egui::CentralPanel::default().show(ui, |ui| {
			if self.scan.is_some() {
				let received = self.scan.as_ref().map(|receiver| receiver.try_recv());
				match received {
					Some(Ok((usb_devices, monitors))) => {
						self.usb_devices = match usb_devices {
							Ok(devices) => devices,
							Err(error) => {
								self.error =
									Some(format!("Could not enumerate USB devices: {error:#}"));
								Vec::new()
							}
						};
						self.monitors = monitors;
						if let Some(config) = self.pending_config.take() {
							self.apply_existing_config(Some(config));
						}
						self.scan = None;
					}
					Some(Err(TryRecvError::Empty)) => {
						ui.horizontal(|ui| {
							ui.spinner();
							ui.label("Scanning USB devices and monitors...");
						});
						ui.ctx().request_repaint_after(Duration::from_millis(100));
						return;
					}
					Some(Err(TryRecvError::Disconnected)) | None => {
						self.scan = None;
					}
				}
			}

			ui.heading("Auto switch setup");
			ui.label(
				"When the selected USB device connects, the checked monitors are switched \
				 to the input shown here.",
			);
			ui.add_space(8.0);
			ui.separator();

			ui.horizontal(|ui| {
				ui.heading("USB device");
				if ui.button("Refresh").clicked() {
					self.refresh_usb();
				}
			});

			if self.usb_devices.is_empty() {
				ui.colored_label(egui::Color32::YELLOW, "No USB devices found.");
			} else {
				egui::ComboBox::from_id_salt("usb_device")
				. width(ui.available_width() - 8.0)
				. selected_text(self.selected_usb_label())
				. show_ui(ui, |ui| {
					for (index, choice) in self.usb_devices.iter().enumerate() {
						ui.selectable_value(&mut self.selected_usb, Some(index), &choice.label);
					}
				});
			}

			ui.add_space(8.0);
			ui.separator();
			ui.heading("Monitors");
			ui.label("The current input of each checked monitor is saved.");

			egui::ScrollArea::vertical()
			. max_height(320.0)
			. show(ui, |ui| {
				if self.monitors.is_empty() {
					ui.colored_label(egui::Color32::YELLOW, "No DDC/CI monitors found.");
				} else {
					for monitor in &mut self.monitors {
						ui.checkbox(
							&mut monitor.selected,
							format!(
								"{}. {} — current: {}",
								monitor.index + 1,
								monitor.name,
								monitor.current_name
							),
						);
					}
				}
			});

			ui.add_space(8.0);
			ui.separator();

			if let Some(error) = &self.error {
				ui.colored_label(egui::Color32::RED, error);
			}

			ui.horizontal(|ui| {
				let can_save = self.selected_usb.is_some()
					&& self.monitors.iter().any(|monitor| monitor.selected);

				if (
					ui
					. add_enabled(can_save, egui::Button::new("OK"))
					. clicked()
				) {
					if let Err(error) = self.save(ui.ctx()) {
						self.error = Some(format!("{error:#}"));
					}
				}

				if ui.button("Cancel").clicked() {
					ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
				}
			});

			if let Some(path) = &self.config_location {
				ui.label(format!("Config path: {}", path.display()));
			}
		});
	}
}

pub fn run() -> anyhow::Result<()> {
	let options = eframe::NativeOptions {
		viewport: egui::ViewportBuilder::default()
		. with_title("Monitor Source - Setup Auto Switch")
		. with_inner_size([760.0, 640.0])
		. with_min_inner_size([560.0, 440.0]),
		..Default::default()
	};

	eframe::run_native(
		"Monitor Source - Setup Auto Switch",
		options,
		Box::new(|_cc| Ok(Box::new(SetupApp::new()))),
	)
	. map_err(|error| anyhow::anyhow!("Could not open the setup window: {error}"))
}

fn list_usb_devices() -> anyhow::Result<Vec<UsbChoice>> {
	let devices = (
		nusb::list_devices()
		. wait()
		. map_err(|error| anyhow::anyhow!("{error}"))?
	);

	let mut choices: Vec<UsbChoice> = (
		devices
		. map(|info| {
			let config = UsbDeviceConfig::from_info(&info);
			let label = config.label();
			UsbChoice { config, label }
		})
		. collect()
	);

	choices.sort_by(|left, right| left.label.cmp(&right.label));
	Ok(choices)
}

fn load_monitor_choices() -> Vec<MonitorChoice> {
	let monitors = ddc::enumerate();

	monitors
	. into_iter()
	. enumerate()
	. map(|(index, monitor)| {
		let current_name = (
			monitor
			. sources
			. iter()
			. find(|source| source.value == monitor.current)
			. map(|source| source.label.clone())
			. unwrap_or_else(|| ddc::input_source_name(monitor.current))
		);

		MonitorChoice {
			id: monitor.id,
			name: monitor.name,
			current: monitor.current,
			current_name,
			index,
			selected: false,
		}
	})
	. collect()
}
