//! Win32 tray icon, popup menu and event loop.
//!
//! The menu is rebuilt every time the icon is clicked, so monitors that were
//! plugged in or removed since the last click show up immediately.

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};

use anyhow::{anyhow, Result};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
	CreateFontIndirectW, DeleteObject, DrawTextW, FillRect, GetDC, GetSysColor, GetSysColorBrush,
	GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode, SetTextColor, COLOR_MENU,
	COLOR_MENUTEXT, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FW_BOLD, HFONT, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODT_MENU};
use windows_sys::Win32::UI::Shell::{
	Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
	AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
	DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, LoadCursorW, LoadIconW,
	PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
	SetWindowLongPtrW, SystemParametersInfoW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW,
	GWLP_USERDATA, HICON, HMENU, IDC_ARROW, IDI_APPLICATION, MF_CHECKED, MF_DISABLED, MF_GRAYED,
	MF_OWNERDRAW, MF_SEPARATOR, MF_STRING, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
	TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE,
	WM_CONTEXTMENU, WM_DESTROY, WM_DRAWITEM, WM_LBUTTONUP, WM_MEASUREITEM, WM_NCCREATE, WM_NULL,
	WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use crate::{auto_switch, ddc, icon, wide};

const WINDOW_CLASS: &str = "MonitorSourceTrayWindow";
const WINDOW_TITLE: &str = "Monitor Source";
const TRAY_TOOLTIP: &str = "Monitor Source - DDC/CI input switcher";
const TRAY_ICON_ID: u32 = 1;
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;

const CMD_EXIT: usize = 1;
const CMD_RESCAN: usize = 2;
const CMD_SETUP: usize = 3;
const CMD_SOURCE_BASE: usize = 100;

struct AppState {
	hwnd: HWND,
	icon: HICON,
	owns_icon: bool,
	icon_added: bool,
	taskbar_created_message: u32,
	heading_font: HFONT,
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
			heading_font: create_heading_font(),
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
		WM_MEASUREITEM => {
			measure_heading(lparam as *mut MEASUREITEMSTRUCT, state.heading_font);
			1
		}
		WM_DRAWITEM => {
			draw_heading(lparam as *const DRAWITEMSTRUCT, state.heading_font);
			1
		}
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
			if !state.heading_font.is_null() {
				DeleteObject(state.heading_font);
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
		let mut headings: Vec<*mut Heading> = Vec::new();

		if monitors.is_empty() {
			append_menu(menu, MF_STRING | MF_GRAYED, 0, "No DDC/CI monitors found");
			append_menu(menu, MF_SEPARATOR, 0, "");
			append_menu(menu, MF_STRING, CMD_SETUP, "Setup Auto Switch...");
			append_menu(menu, MF_STRING, CMD_RESCAN, "Rescan");
		} else {
			let multiple = monitors.len() > 1;
			for (index, monitor) in monitors.iter().enumerate() {
				let title = if multiple {
					format!("{}. {}", index + 1, monitor.name)
				} else {
					monitor.name.clone()
				};
				append_heading(menu, &title, &mut headings);

				if monitor.sources.is_empty() {
					append_menu(
						menu,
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
						append_menu(menu, flags, id, &source.label);
						actions.push(MenuAction {
							monitor_index: index,
							value: source.value,
						});
					}
				}
			}
			append_menu(menu, MF_SEPARATOR, 0, "");
			append_menu(menu, MF_STRING, CMD_SETUP, "Setup Auto Switch...");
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
		for heading in headings {
			drop(Box::from_raw(heading));
		}

		let command = command as usize;
		match command {
			0 => return,
			CMD_EXIT => {
				DestroyWindow(hwnd);
				return;
			}
			CMD_RESCAN => continue,
			CMD_SETUP => {
				if let Err(error) = auto_switch::spawn_setup() {
					wide::message_box_error(
						WINDOW_TITLE,
						&format!("Could not open the auto switch setup window.\n\n{error:#}"),
					);
				}
				return;
			}
			_ if command >= CMD_SOURCE_BASE => {
				let action_index = command - CMD_SOURCE_BASE;
				if let Some(action) = actions.get(action_index) {
					let monitor = &mut monitors[action.monitor_index];
					let monitor_label = monitor.name.clone();
					let source_label = monitor
						.sources
						.iter()
						.find(|source| source.value == action.value)
						.map(|source| source.label.clone())
						.unwrap_or_else(|| ddc::input_source_name(action.value));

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

/// Data behind an owner-drawn group heading.
struct Heading {
	text: Vec<u16>,
}

unsafe fn append_heading(menu: HMENU, text: &str, headings: &mut Vec<*mut Heading>) {
	let heading = Box::into_raw(Box::new(Heading {
		text: wide::to_wide(text),
	}));
	if AppendMenuW(menu, MF_OWNERDRAW | MF_DISABLED, 0, heading as *const u16) != 0 {
		headings.push(heading);
	} else {
		drop(Box::from_raw(heading));
	}
}

/// Create a bold version of the system menu font for group headings.
unsafe fn create_heading_font() -> HFONT {
	let mut metrics: NONCLIENTMETRICSW = zeroed();
	metrics.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
	if SystemParametersInfoW(
		SPI_GETNONCLIENTMETRICS,
		metrics.cbSize,
		&mut metrics as *mut _ as *mut c_void,
		0,
	) == 0
	{
		return null_mut();
	}

	let mut logfont = metrics.lfMenuFont;
	logfont.lfWeight = FW_BOLD as i32;
	CreateFontIndirectW(&logfont)
}

unsafe fn measure_heading(item: *mut MEASUREITEMSTRUCT, font: HFONT) {
	if item.is_null() {
		return;
	}
	let item = &mut *item;
	if item.CtlType != ODT_MENU || item.itemData == 0 {
		return;
	}
	let heading = &*(item.itemData as *const Heading);

	let hdc = GetDC(null_mut());
	if hdc.is_null() {
		item.itemWidth = 160;
		item.itemHeight = 28;
		return;
	}

	let old_font = if font.is_null() {
		null_mut()
	} else {
		SelectObject(hdc, font)
	};
	let mut size = zeroed::<SIZE>();
	GetTextExtentPoint32W(
		hdc,
		heading.text.as_ptr(),
		heading.text.len().saturating_sub(1) as i32,
		&mut size,
	);
	if !old_font.is_null() {
		SelectObject(hdc, old_font);
	}
	ReleaseDC(null_mut(), hdc);

	item.itemWidth = (size.cx + 24) as u32;
	item.itemHeight = (size.cy + 16) as u32;
}

unsafe fn draw_heading(item: *const DRAWITEMSTRUCT, font: HFONT) {
	if item.is_null() {
		return;
	}
	let item = &*item;
	if item.CtlType != ODT_MENU || item.itemData == 0 {
		return;
	}
	let heading = &*(item.itemData as *const Heading);
	let mut rect = item.rcItem;

	FillRect(item.hDC, &rect, GetSysColorBrush(COLOR_MENU));
	let old_font = if font.is_null() {
		null_mut()
	} else {
		SelectObject(item.hDC, font)
	};
	SetBkMode(item.hDC, TRANSPARENT as i32);
	SetTextColor(item.hDC, GetSysColor(COLOR_MENUTEXT));
	rect.left += 10;
	rect.right -= 4;
	DrawTextW(
		item.hDC,
		heading.text.as_ptr(),
		heading.text.len().saturating_sub(1) as i32,
		&mut rect,
		DT_LEFT | DT_VCENTER | DT_SINGLELINE,
	);
	if !old_font.is_null() {
		SelectObject(item.hDC, old_font);
	}
}
