//! Win32 tray icon, popup menu and event loop.
//!
//! The menu is rebuilt every time the icon is clicked, so monitors that were
//! plugged in or removed since the last click show up immediately.

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};

use anyhow::{anyhow, Result};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
	Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
	AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
	DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, LoadCursorW, LoadIconW,
	PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
	SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON,
	HMENU, IDC_ARROW, IDI_APPLICATION, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
	TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE,
	WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_NCCREATE, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
	WS_OVERLAPPED,
};

use crate::{ddc, icon, wide};

const WINDOW_CLASS: &str = "MonitorSourceTrayWindow";
const WINDOW_TITLE: &str = "Monitor Source";
const TRAY_TOOLTIP: &str = "Monitor Source - DDC/CI input switcher";
const TRAY_ICON_ID: u32 = 1;
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;

const CMD_EXIT: usize = 1;
const CMD_RESCAN: usize = 2;
const CMD_SOURCE_BASE: usize = 100;

struct AppState {
	hwnd: HWND,
	icon: HICON,
	owns_icon: bool,
	icon_added: bool,
	taskbar_created_message: u32,
}

struct MenuAction {
	monitor_index: usize,
	value: u16,
}

pub fn run() -> Result<()> {
	unsafe {
		let hinstance = GetModuleHandleW(null());
		if hinstance.is_null() {
			return Err(anyhow!("GetModuleHandleW failed"));
		}

		let mut owns_icon = true;
		let icon = icon::create(hinstance).unwrap_or_else(|| {
			owns_icon = false;
			LoadIconW(null_mut(), IDI_APPLICATION)
		});
		if icon.is_null() {
			return Err(anyhow!("Could not create the tray icon"));
		}

		let taskbar_created = {
			let name = wide::to_wide("TaskbarCreated");
			RegisterWindowMessageW(name.as_ptr())
		};

		let class_name = wide::to_wide(WINDOW_CLASS);
		let window_title = wide::to_wide(WINDOW_TITLE);

		let wc = WNDCLASSW {
			style: 0,
			lpfnWndProc: Some(window_proc),
			cbClsExtra: 0,
			cbWndExtra: 0,
			hInstance: hinstance,
			hIcon: icon,
			hCursor: LoadCursorW(null_mut(), IDC_ARROW),
			hbrBackground: null_mut(),
			lpszMenuName: null(),
			lpszClassName: class_name.as_ptr(),
		};
		if RegisterClassW(&wc) == 0 {
			return Err(anyhow!("RegisterClassW failed"));
		}

		let state = Box::new(AppState {
			hwnd: null_mut(),
			icon,
			owns_icon,
			icon_added: false,
			taskbar_created_message: taskbar_created,
		});
		let state_ptr = Box::into_raw(state);

		let hwnd = CreateWindowExW(
			0,
			class_name.as_ptr(),
			window_title.as_ptr(),
			WS_OVERLAPPED,
			0,
			0,
			0,
			0,
			null_mut(),
			null_mut(),
			hinstance,
			state_ptr as *const c_void,
		);
		if hwnd.is_null() {
			// A failed CreateWindowExW may already have sent WM_DESTROY, so the
			// state is intentionally left alone here; the process is about to
			// exit anyway.
			return Err(anyhow!("CreateWindowExW failed"));
		}

		if !add_tray_icon(hwnd, icon) {
			DestroyWindow(hwnd);
			return Err(anyhow!("Shell_NotifyIconW(NIM_ADD) failed"));
		}
		(*state_ptr).icon_added = true;

		let mut message = zeroed();
		loop {
			let result = GetMessageW(&mut message, null_mut(), 0, 0);
			if result == 0 {
				break; // WM_QUIT
			}
			if result == -1 {
				return Err(anyhow!("GetMessageW failed"));
			}
			TranslateMessage(&message);
			DispatchMessageW(&message);
		}
	}

	Ok(())
}

unsafe extern "system" fn window_proc(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	if message == WM_NCCREATE {
		let create = lparam as *const CREATESTRUCTW;
		if !create.is_null() {
			let state = (*create).lpCreateParams as *mut AppState;
			SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
			if !state.is_null() {
				(*state).hwnd = hwnd;
			}
		}
		return 1;
	}

	let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
	if state_ptr.is_null() {
		return DefWindowProcW(hwnd, message, wparam, lparam);
	}
	let state = &mut *state_ptr;

	if state.taskbar_created_message != 0 && message == state.taskbar_created_message {
		// Explorer restarted; the old icon and its registration are gone.
		state.icon_added = add_tray_icon(state.hwnd, state.icon);
		return 0;
	}

	match message {
		TRAY_CALLBACK_MESSAGE => {
			let event = (lparam as usize & 0xFFFF) as u32;
			if event == WM_LBUTTONUP || event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
				show_menu(hwnd);
			}
			0
		}
		WM_CLOSE => {
			DestroyWindow(hwnd);
			0
		}
		WM_DESTROY => {
			remove_tray_icon(state);
			if state.owns_icon {
				icon::destroy(state.icon);
			}
			// The state is owned by this window and is freed exactly once.
			SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
			drop(Box::from_raw(state_ptr));
			PostQuitMessage(0);
			0
		}
		_ => DefWindowProcW(hwnd, message, wparam, lparam),
	}
}

unsafe fn show_menu(hwnd: HWND) {
	loop {
		let mut monitors = ddc::enumerate();
		let menu = CreatePopupMenu();
		if menu.is_null() {
			return;
		}
		let mut actions = Vec::new();

		if monitors.is_empty() {
			append_menu(menu, MF_STRING | MF_GRAYED, 0, "No DDC/CI monitors found");
			append_menu(menu, MF_SEPARATOR, 0, "");
			append_menu(menu, MF_STRING, CMD_RESCAN, "Rescan");
		} else {
			let multiple = monitors.len() > 1;
			for (index, monitor) in monitors.iter().enumerate() {
				let submenu = CreatePopupMenu();
				if submenu.is_null() {
					continue;
				}

				if monitor.sources.is_empty() {
					append_menu(
						submenu,
						MF_STRING | MF_GRAYED,
						0,
						"No input sources reported",
					);
				} else {
					for source in &monitor.sources {
						let id = CMD_SOURCE_BASE + actions.len();
						let flags = if source.value == monitor.current {
							MF_STRING | MF_CHECKED
						} else {
							MF_STRING
						};
						append_menu(submenu, flags, id, &source.label);
						actions.push(MenuAction {
							monitor_index: index,
							value: source.value,
						});
					}
				}

				let label = if multiple {
					format!("{}. {}", index + 1, monitor.label)
				} else {
					monitor.label.clone()
				};
				append_menu(menu, MF_POPUP, submenu as usize, &label);
			}
			append_menu(menu, MF_SEPARATOR, 0, "");
			append_menu(menu, MF_STRING, CMD_RESCAN, "Rescan");
		}

		append_menu(menu, MF_SEPARATOR, 0, "");
		append_menu(menu, MF_STRING, CMD_EXIT, "Exit");

		let mut point = zeroed();
		GetCursorPos(&mut point);
		SetForegroundWindow(hwnd);
		let command = TrackPopupMenu(
			menu,
			TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
			point.x,
			point.y,
			0,
			hwnd,
			null(),
		);
		PostMessageW(hwnd, WM_NULL, 0, 0);
		DestroyMenu(menu);

		let command = command as usize;
		match command {
			0 => return,
			CMD_EXIT => {
				DestroyWindow(hwnd);
				return;
			}
			CMD_RESCAN => continue,
			_ if command >= CMD_SOURCE_BASE => {
				let action_index = command - CMD_SOURCE_BASE;
				if let Some(action) = actions.get(action_index) {
					let monitor = &mut monitors[action.monitor_index];
					let monitor_label = monitor.label.clone();
					let source_label = (
						monitor
						. sources
						. iter()
						. find(|source| source.value == action.value)
						. map(|source| source.label.clone())
						. unwrap_or_else(|| ddc::input_source_name(action.value))
					);

					if let Err(error) = ddc::switch_input(monitor, action.value) {
						wide::message_box_error(
							WINDOW_TITLE,
							&format!(
								"Could not switch \"{monitor_label}\" to {source_label}.\n\n{error}"
							),
						);
					}
				}
				return;
			}
			_ => return,
		}
	}
}

unsafe fn add_tray_icon(hwnd: HWND, icon: HICON) -> bool {
	let mut data = NOTIFYICONDATAW {
		cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
		hWnd: hwnd,
		uID: TRAY_ICON_ID,
		uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
		uCallbackMessage: TRAY_CALLBACK_MESSAGE,
		hIcon: icon,
		..Default::default()
	};

	let tooltip = wide::to_wide(TRAY_TOOLTIP);
	let length = tooltip.len().min(data.szTip.len());
	data.szTip[..length].copy_from_slice(&tooltip[..length]);
	if length == data.szTip.len() {
		data.szTip[length - 1] = 0;
	}

	Shell_NotifyIconW(NIM_ADD, &data) != 0
}

unsafe fn remove_tray_icon(state: &AppState) {
	if !state.icon_added {
		return;
	}
	let data = NOTIFYICONDATAW {
		cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
		hWnd: state.hwnd,
		uID: TRAY_ICON_ID,
		..Default::default()
	};
	Shell_NotifyIconW(NIM_DELETE, &data);
}

unsafe fn append_menu(menu: HMENU, flags: u32, id: usize, text: &str) {
	// Ampersands are accelerators in Win32 menus.
	let text = wide::to_wide(&text.replace('&', "&&"));
	AppendMenuW(menu, flags, id, text.as_ptr());
}
