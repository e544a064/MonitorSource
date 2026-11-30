//! Auto-switch configuration and USB hotplug watcher.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nusb::MaybeFuture;
use serde::{Deserialize, Serialize};

use crate::ddc;

pub const CONFIG_FILE_NAME: &str = "auto-switch.json";
const LOG_FILE_NAME: &str = "auto-switch.log";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoSwitchConfig {
	pub usb_device: UsbDeviceConfig,
	pub monitors: Vec<MonitorTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbDeviceConfig {
	pub vendor_id: u16,
	pub product_id: u16,
	#[serde(default)]
	pub serial_number: Option<String>,
	#[serde(default)]
	pub manufacturer: Option<String>,
	#[serde(default)]
	pub product: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorTarget {
	pub id: String,
	pub name: String,
	pub input_source: u16,
	#[serde(default)]
	pub input_name: String,
	#[serde(default)]
	pub index: usize,
}

impl UsbDeviceConfig {
	pub fn from_info(info: &nusb::DeviceInfo) -> Self {
		Self {
			vendor_id: info.vendor_id(),
			product_id: info.product_id(),
			serial_number: info.serial_number().map(str::to_owned),
			manufacturer: info.manufacturer_string().map(str::to_owned),
			product: info.product_string().map(str::to_owned),
		}
	}

	pub fn matches(&self, info: &nusb::DeviceInfo) -> bool {
		if info.vendor_id() != self.vendor_id || info.product_id() != self.product_id {
			return false;
		}

		let Some(expected_serial) = &self.serial_number else {
			return true;
		};

		if info.serial_number() == Some(expected_serial.as_str()) {
			return true;
		}

		info
		. get_serial_number_string()
		. wait()
		. ok()
		. flatten()
		. as_deref()
		== Some(expected_serial.as_str())
	}

	pub fn label(&self) -> String {
		let mut label = String::new();

		if let Some(manufacturer) = &self.manufacturer {
			if !manufacturer.is_empty() {
				label.push_str(manufacturer);
				label.push(' ');
			}
		}

		label.push_str(self.product.as_deref().unwrap_or("USB device"));
		label.push_str(&format!(
			" ({:04X}:{:04X})",
			self.vendor_id, self.product_id
		));

		if let Some(serial) = &self.serial_number {
			label.push_str(&format!(" [{serial}]"));
		}

		label
	}

	pub fn same_device(&self, other: &Self) -> bool {
		self.vendor_id == other.vendor_id
		&& self.product_id == other.product_id
		&& self.serial_number == other.serial_number
	}
}

/// Path of the JSON configuration, next to the executable.
///
/// For an AppImage, `current_exe()` points inside the temporary mount, so the
/// `APPIMAGE` environment variable is used to keep the file next to the actual
/// AppImage.
pub fn config_path() -> Option<PathBuf> {
	let executable = appimage_path().or_else(|| std::env::current_exe().ok())?;
	Some(executable.parent()?.join(CONFIG_FILE_NAME))
}

#[cfg(target_os = "linux")]
fn appimage_path() -> Option<PathBuf> {
	std::env::var_os("APPIMAGE").map(PathBuf::from)
}

#[cfg(not(target_os = "linux"))]
fn appimage_path() -> Option<PathBuf> {
	None
}

pub fn load_config() -> Option<AutoSwitchConfig> {
	let path = config_path()?;
	let text = std::fs::read_to_string(path).ok()?;
	serde_json::from_str(&text).ok()
}

pub fn save_config(config: &AutoSwitchConfig) -> anyhow::Result<PathBuf> {
	let path = (
		config_path()
		. ok_or_else(|| anyhow::anyhow!("Could not determine the executable directory"))?
	);
	let json = serde_json::to_string_pretty(config)?;
	let temporary = path.with_extension("json.tmp");

	std::fs::write(&temporary, json)?;

	#[cfg(windows)]
	if path.exists() {
		std::fs::remove_file(&path)?;
	}

	if let Err(error) = std::fs::rename(&temporary, &path) {
		// Windows cannot replace an existing file with rename().
		std::fs::remove_file(&path).ok();
		std::fs::rename(&temporary, &path)
		. map_err(|_| anyhow::anyhow!("Could not replace {}: {error}", path.display()))?;
	}

	Ok(path)
}

/// Start a background thread that watches USB hotplug events.
pub fn start_watcher() {
	let spawned = (
		std::thread::Builder::new()
		. name("monitor-source-usb".to_string())
		. spawn(|| {
			if let Err(error) = watch_loop() {
				log(&format!("USB watcher stopped: {error:#}"));
			}
		})
	);

	if let Err(error) = spawned {
		log(&format!("Could not start the USB watcher: {error}"));
	}
}

/// Open the setup window by launching this executable with `--setup`.
pub fn spawn_setup() -> anyhow::Result<()> {
	let executable = std::env::current_exe()?;
	std::process::Command::new(executable)
	. arg("--setup")
	. spawn()?;
	Ok(())
}

fn watch_loop() -> anyhow::Result<()> {
	use futures_lite::stream::block_on;

	let watch = (
		nusb::watch_devices()
		. map_err(|error| anyhow::anyhow!("Could not watch USB devices: {error}"))?
	);

	let mut config = load_config();
	let mut matching = matching_device_ids(config.as_ref());
	if let Some(config) = &config {
		log(&format!(
			"Watching for USB device: {}",
			config.usb_device.label()
		));
	}

	for event in block_on(watch) {
		// The setup window writes the JSON from another process. Re-read it on
		// every event so a newly configured device starts working immediately
		// after the next unplug/replug cycle.
		let latest = load_config();
		if latest != config {
			config = latest;
			matching = matching_device_ids(config.as_ref());
		}

		match event {
			nusb::hotplug::HotplugEvent::Connected(info) => {
				let Some(config) = &config else {
					continue;
				};
				if config.usb_device.matches(&info) {
					let was_empty = matching.is_empty();
					matching.insert(info.id());
					if was_empty {
						log(&format!(
							"USB device connected: {}",
							config.usb_device.label()
						));
						// Give docks/KVMs a moment to finish exposing all of
						// their devices before touching the monitors.
						std::thread::sleep(Duration::from_secs(2));
						switch_monitors(config);
					}
				}
			}
			nusb::hotplug::HotplugEvent::Disconnected(id) => {
				// Remove after the optional config re-baseline: list_devices()
				// may still show the device during the disconnect event.
				matching.remove(&id);
			}
		}
	}

	Ok(())
}

fn matching_device_ids(config: Option<&AutoSwitchConfig>) -> HashSet<nusb::DeviceId> {
	let Some(config) = config else {
		return HashSet::new();
	};

	match nusb::list_devices().wait() {
		Ok(devices) => (
			devices
			. filter(|info| config.usb_device.matches(info))
			. map(|info| info.id())
			. collect()
		),
		Err(error) => {
			log(&format!("Could not list USB devices: {error}"));
			HashSet::new()
		}
	}
}

fn switch_monitors(config: &AutoSwitchConfig) {
	let mut monitors = ddc::enumerate_for_auto_switch();

	for target in &config.monitors {
		let Some(index) = find_monitor(&monitors, target) else {
			log(&format!(
				"Could not find monitor \"{}\" for auto switch",
				target.name
			));
			continue;
		};

		if !should_switch(monitors[index].current, target.input_source) {
			log(&format!(
				"\"{}\" is already on {} (0x{:02X}); not switching",
				target.name, target.input_name, target.input_source
			));
			continue;
		}

		match ddc::switch_input(&mut monitors[index], target.input_source) {
			Ok(()) => log(&format!(
				"Switched \"{}\" to {} (0x{:02X})",
				target.name, target.input_name, target.input_source
			)),
			Err(error) => log(&format!(
				"Could not switch \"{}\" to {} (0x{:02X}): {error:#}",
				target.name, target.input_name, target.input_source
			)),
		}
	}
}

fn find_monitor(monitors: &[ddc::MonitorEntry], target: &MonitorTarget) -> Option<usize> {
	if let Some(index) = monitors.iter().position(|monitor| monitor.id == target.id) {
		return Some(index);
	}

	let by_name: Vec<usize> = (
		monitors
		. iter()
		. enumerate()
		. filter(|(_, monitor)| monitor.name == target.name)
		. map(|(index, _)| index)
		. collect()
	);

	if by_name.len() == 1 {
		return Some(by_name[0]);
	}

	monitors
	. get(target.index)
	. filter(|monitor| monitor.name == target.name)
	. map(|_| target.index)
}

fn should_switch(current: u16, target: u16) -> bool {
	current == 0 || current != target
}

fn log(message: &str) {
	eprintln!("monitor-source: {message}");

	let Some(path) = config_path().map(|path| path.with_file_name(LOG_FILE_NAME)) else {
		return;
	};
	let Ok(mut file) = (
		std::fs::OpenOptions::new()
		. create(true)
		. append(true)
		. open(path)
	)
	else {
		return;
	};

	let timestamp = (
		SystemTime::now()
		. duration_since(UNIX_EPOCH)
		. unwrap_or_default()
		. as_secs()
	);
	let _ = writeln!(file, "[{timestamp}] {message}");
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sample_config() -> AutoSwitchConfig {
		AutoSwitchConfig {
			usb_device: UsbDeviceConfig {
				vendor_id: 0x1234,
				product_id: 0x5678,
				serial_number: Some("ABC123".into()),
				manufacturer: Some("Example".into()),
				product: Some("Switch".into()),
			},
			monitors: vec![MonitorTarget {
				id: "i2c:/dev/i2c-4".into(),
				name: "Example Monitor".into(),
				input_source: 0x11,
				input_name: "HDMI 1".into(),
				index: 0,
			}],
		}
	}

	#[test]
	fn config_json_roundtrip() {
		let config = sample_config();
		let json = serde_json::to_string_pretty(&config).expect("serialize");
		let parsed: AutoSwitchConfig = serde_json::from_str(&json).expect("deserialize");
		assert_eq!(parsed, config);
	}

	#[test]
	fn usb_identity_matching() {
		let config = sample_config().usb_device;
		let same = UsbDeviceConfig {
			manufacturer: None,
			product: None,
			..config.clone()
		};
		assert!(config.same_device(&same));

		let different_serial = UsbDeviceConfig {
			serial_number: Some("OTHER".into()),
			..same
		};
		assert!(!config.same_device(&different_serial));
	}

	#[test]
	fn skips_only_when_input_is_known_and_equal() {
		assert!(!should_switch(0x11, 0x11));
		assert!(should_switch(0x12, 0x11));
		assert!(should_switch(0, 0x11));
	}
}
