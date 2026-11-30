//! Monitor discovery and input-source switching over DDC/CI.

use std::time::Duration;

use ddc::Ddc;
use mccs::Capabilities;

#[cfg(windows)]
use ddc_hi::Display;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

/// VCP code 0x60: "Input Select".
pub const INPUT_SOURCE_CODE: u8 = 0x60;

/// A DDC/CI-capable monitor and the inputs it exposes.
pub struct MonitorEntry {
	handle: Handle,
	pub id: String,
	pub name: String,
	pub current: u16,
	pub sources: Vec<InputSource>,
}

enum Handle {
	#[cfg(windows)]
	WinApi(Display),
	#[cfg(target_os = "linux")]
	I2c(PathBuf),
}

/// One selectable input source.
#[derive(Clone, Debug)]
pub struct InputSource {
	pub value: u16,
	pub label: String,
}

/// Enumerate every attached display and keep the ones that answer the
/// Input Select VCP code. Non-DDC/CI displays (and displays with DDC/CI turned
/// off in their OSD) simply do not show up in the menu.
#[cfg(windows)]
pub fn enumerate() -> Vec<MonitorEntry> {
	enumerate_impl(true)
}

/// Like [`enumerate`], but keeps monitors whose current-input read failed.
/// Used by auto switching: an unknown reading must not prevent a switch.
#[cfg(windows)]
pub(crate) fn enumerate_for_auto_switch() -> Vec<MonitorEntry> {
	enumerate_impl(false)
}

#[cfg(windows)]
fn enumerate_impl(require_current: bool) -> Vec<MonitorEntry> {
	let mut monitors = Vec::new();

	for mut display in Display::enumerate() {
		let current = read_current_input(&mut display);
		if require_current && current.is_none() {
			continue;
		}
		let current = current.unwrap_or(0);

		let capabilities = display.handle.capabilities().ok();
		let name = (
			capabilities
			. as_ref()
			. and_then(|capabilities| capabilities.model.clone())
			. or_else(|| display.info.model_name.clone())
			. or_else(|| display.info.manufacturer_id.clone())
			. unwrap_or_else(|| display.info.id.clone())
		);

		let sources = build_sources(capabilities.as_ref(), current);
		let id = format!("winapi:{}:{name}", display.info.id);
		monitors.push(MonitorEntry {
			handle: Handle::WinApi(display),
			id,
			name,
			current,
			sources,
		});
	}

	monitors
}

/// Linux counterpart of [`enumerate`]. It probes the i2c-dev buses directly so
/// no libudev or GTK dependency is required at build time.
#[cfg(target_os = "linux")]
pub fn enumerate() -> Vec<MonitorEntry> {
	enumerate_impl(true)
}

/// Linux counterpart of [`enumerate_for_auto_switch`].
#[cfg(target_os = "linux")]
pub(crate) fn enumerate_for_auto_switch() -> Vec<MonitorEntry> {
	enumerate_impl(false)
}

#[cfg(target_os = "linux")]
fn enumerate_impl(require_current: bool) -> Vec<MonitorEntry> {
	let mut monitors = Vec::new();

	for path in i2c_device_paths() {
		let Ok(mut ddc) = ddc_i2c::from_i2c_device(&path) else {
			continue;
		};
		let current = read_current_input_i2c(&mut ddc);
		if require_current && current.is_none() {
			continue;
		}

		let capabilities = (
			ddc
			. capabilities_string()
			. ok()
			. and_then(|bytes| {
				let text = String::from_utf8_lossy(&bytes);
				mccs_caps::parse_capabilities(text.trim_matches('\0').trim()).ok()
			})
		);

		// When the current-input read failed, require a capability string so
		// unrelated i2c buses are not mistaken for monitors.
		if current.is_none() && capabilities.is_none() {
			continue;
		}
		let current = current.unwrap_or(0);

		let name = (
			capabilities
			. as_ref()
			. and_then(|capabilities| capabilities.model.clone())
			. or_else(|| read_edid_model(&mut ddc))
			. unwrap_or_else(|| {
				path.file_name()
				. map(|name| name.to_string_lossy().into_owned())
				. unwrap_or_else(|| "Monitor".to_string())
			})
		);

		let sources = build_sources(capabilities.as_ref(), current);
		let id = format!("i2c:{}", path.display());
		monitors.push(MonitorEntry {
			handle: Handle::I2c(path),
			id,
			name,
			current,
			sources,
		});
	}

	monitors
}

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("Monitor Source currently supports Windows and Linux only.");

/// Send the Input Select command to a monitor.
pub fn switch_input(monitor: &mut MonitorEntry, value: u16) -> anyhow::Result<()> {
	match &mut monitor.handle {
		#[cfg(windows)]
		Handle::WinApi(display) => (
			display
			. handle
			. set_vcp_feature(INPUT_SOURCE_CODE, value)
		),
		#[cfg(target_os = "linux")]
		Handle::I2c(path) => {
			let mut ddc = ddc_i2c::from_i2c_device(path)?;
			ddc.set_vcp_feature(INPUT_SOURCE_CODE, value)?;
			Ok(())
		}
	}
}

/// Some monitors need a moment before they answer; retry a couple of times.
#[cfg(windows)]
fn read_current_input(display: &mut Display) -> Option<u16> {
	for attempt in 0..3 {
		match display.handle.get_vcp_feature(INPUT_SOURCE_CODE) {
			Ok(value) => return Some(value.value()),
			Err(_) if attempt < 2 => {
				std::thread::sleep(Duration::from_millis(50));
			}
			Err(_) => return None,
		}
	}
	None
}

#[cfg(target_os = "linux")]
fn read_current_input_i2c(ddc: &mut ddc_i2c::I2cDeviceDdc) -> Option<u16> {
	for attempt in 0..3 {
		match ddc.get_vcp_feature(INPUT_SOURCE_CODE) {
			Ok(value) => return Some(value.value()),
			Err(_) if attempt < 2 => {
				std::thread::sleep(Duration::from_millis(50));
			}
			Err(_) => return None,
		}
	}
	None
}

#[cfg(target_os = "linux")]
fn read_edid_model(ddc: &mut ddc_i2c::I2cDeviceDdc) -> Option<String> {
	use ddc::Edid;

	let mut data = vec![0u8; 0x80];
	ddc.read_edid(0, &mut data).ok()?;
	let parsed = edid::parse(&data).to_result().ok()?;

	parsed
	. descriptors
	. into_iter()
	. find_map(|descriptor| match descriptor {
		edid::Descriptor::ProductName(name) => Some(name),
		_ => None,
	})
}

/// Find likely DDC/CI i2c buses. This mirrors the filtering ddcutil/ddc-i2c
/// apply to avoid probing unrelated SMBus adapters.
#[cfg(target_os = "linux")]
fn i2c_device_paths() -> Vec<PathBuf> {
	let mut paths = Vec::new();
	let Ok(entries) = std::fs::read_dir("/dev") else {
		return paths;
	};

	for entry in entries.flatten() {
		let file_name = entry.file_name();
		let file_name = file_name.to_string_lossy();
		let Some(number) = file_name.strip_prefix("i2c-") else {
			continue;
		};
		if number.parse::<u32>().is_err() {
			continue;
		}

		let sysfs_name = format!("/sys/class/i2c-dev/{file_name}/name");
		if let Ok(adapter_name) = std::fs::read_to_string(sysfs_name) {
			let adapter_name = adapter_name.trim();
			if (
				["SMBus", "soc:i2cdsi", "smu", "mac-io", "u4"]
				. iter()
				. any(|prefix| adapter_name.starts_with(prefix))
			) {
				continue;
			}
		}

		paths.push(entry.path());
	}

	paths.sort();
	paths
}

/// Prefer the monitor's own capability string, which lists exactly the inputs
/// it supports. If the monitor does not report the list, fall back to the most
/// common standard values.
fn build_sources(capabilities: Option<&Capabilities>, current: u16) -> Vec<InputSource> {
	let mut sources = Vec::new();

	if let Some(descriptor) = (
		capabilities.and_then(|capabilities| capabilities.vcp_features.get(&INPUT_SOURCE_CODE))
	) {
		for (&value, name) in &descriptor.values {
			// Some monitors include 0 ("no input") in their capability list.
			if value == 0 {
				continue;
			}
			let value = u16::from(value);
			let label = (
				name
				. clone()
				. filter(|name| !name.trim().is_empty())
				. unwrap_or_else(|| input_source_name(value))
			);
			sources.push(InputSource { value, label });
		}
	}

	if sources.is_empty() {
		sources = fallback_sources();
	}

	// Always make the current input visible, even if the monitor did not list it.
	if current != 0 && !sources.iter().any(|source| source.value == current) {
		sources.push(InputSource {
			value: current,
			label: input_source_name(current),
		});
	}

	sources.sort_by_key(|source| source.value);
	sources.dedup_by_key(|source| source.value);
	sources
}

fn fallback_sources() -> Vec<InputSource> {
	// The inputs found on the overwhelming majority of DDC/CI monitors.
	[0x01, 0x03, 0x0f, 0x10, 0x11, 0x12, 0x19, 0x1b]
	. into_iter()
	. map(|value| InputSource {
		value,
		label: input_source_name(value),
	})
	. collect()
}

/// Human-readable names for the standard MCCS 2.x Input Select values.
pub fn input_source_name(value: u16) -> String {
	let name = match value {
		0x01 => "VGA 1",
		0x02 => "VGA 2",
		0x03 => "DVI 1",
		0x04 => "DVI 2",
		0x05 => "Composite 1",
		0x06 => "Composite 2",
		0x07 => "S-Video 1",
		0x08 => "S-Video 2",
		0x09 => "Tuner 1",
		0x0a => "Tuner 2",
		0x0b => "Tuner 3",
		0x0c => "Component 1",
		0x0d => "Component 2",
		0x0e => "Component 3",
		0x0f => "DisplayPort 1",
		0x10 => "DisplayPort 2",
		0x11 => "HDMI 1",
		0x12 => "HDMI 2",
		0x19 => "USB-C 1",
		0x1b => "USB-C",
		_ => return format!("Input 0x{value:02X}"),
	};
	name.to_string()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_standard_inputs() {
		assert_eq!(input_source_name(0x01), "VGA 1");
		assert_eq!(input_source_name(0x0f), "DisplayPort 1");
		assert_eq!(input_source_name(0x11), "HDMI 1");
		assert_eq!(input_source_name(0x1b), "USB-C");
		assert_eq!(input_source_name(0x42), "Input 0x42");
	}

	#[test]
	fn fallback_list_contains_current_input() {
		let sources = build_sources(None, 0x21);
		assert!(sources.iter().any(|source| source.value == 0x11));
		assert!(sources.iter().any(|source| source.value == 0x21));
		assert!(sources.windows(2).all(|pair| pair[0].value < pair[1].value));
	}

	#[test]
	fn capabilities_drive_the_source_list() {
		let capabilities = mccs_caps::parse_capabilities(
			"(prot(monitor)type(lcd)27UD58cmds(01 02 03 0C E3 F3)vcp(02 04 05 08 10 12 14(05 08 0B ) 16 18 1A 52 60( 11 12 0F 10 00) AC AE B2 B6 C0 C6 C8 C9 D6(01 04) DF 62 8D F4 F5(01 02) F6(00 01 02) 4D 4E 4F 15(01 06 11 13 14 28 29 32 48) F7(00 01 02 03) F8(00 01) F9 E4 E5 E6 E7 E8 E9 EA EB EF FD(00 01) FE(00 01 02) FF)mccs_ver(2.1)mswhql(1))",
		)
		.expect("capability string should parse");

		let sources = build_sources(Some(&capabilities), 0x11);
		let values: Vec<u16> = sources.iter().map(|source| source.value).collect();
		assert_eq!(values, vec![0x0f, 0x10, 0x11, 0x12]);

		let hdmi = (
			sources
			. iter()
			. find(|source| source.value == 0x11)
			. expect("HDMI 1 should be listed")
		);
		assert_eq!(hdmi.label, "HDMI 1");
	}
}
