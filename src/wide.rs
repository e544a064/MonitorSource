//! Small helpers for passing Rust strings to Win32.

use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

/// Encode `text` as a NUL-terminated UTF-16 string.
pub fn to_wide(text: &str) -> Vec<u16> {
	text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a modal error dialog. Used only when the tray app itself cannot start
/// or when a DDC/CI request fails after the user explicitly asked for it.
pub fn message_box_error(title: &str, text: &str) {
	let title = to_wide(title);
	let text = to_wide(text);
	unsafe {
		MessageBoxW(
			std::ptr::null_mut(),
			text.as_ptr(),
			title.as_ptr(),
			MB_OK | MB_ICONERROR,
		);
	}
}
