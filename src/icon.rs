//! A tiny monitor icon drawn in code, so the executable needs no assets.

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIcon, DestroyIcon, HICON};

const SIZE: usize = 32;

const BEZEL: [u8; 4] = [28, 32, 39, 255];
const BEZEL_EDGE: [u8; 4] = [72, 82, 96, 255];
const SCREEN_TOP: [u8; 4] = [32, 92, 224, 255];
const SCREEN_BOTTOM: [u8; 4] = [104, 202, 255, 255];
const GLYPH: [u8; 4] = [255, 255, 255, 235];
const LED: [u8; 4] = [92, 226, 140, 255];

/// Draw a 32x32 monitor icon and turn it into an `HICON`.
pub unsafe fn create(hinstance: HINSTANCE) -> Option<HICON> {
	// Build a 32x32 BGRA bitmap plus a 1-bit AND mask.
	let mut bgra = vec![0u8; SIZE * SIZE * 4];
	let mut opaque = vec![false; SIZE * SIZE];

	let mut put = |x: i32, y: i32, color: [u8; 4]| {
		if !(0..SIZE as i32).contains(&x) || !(0..SIZE as i32).contains(&y) {
			return;
		}
		let index = y as usize * SIZE + x as usize;
		opaque[index] = true;
		let offset = index * 4;
		bgra[offset] = color[2]; // B
		bgra[offset + 1] = color[1]; // G
		bgra[offset + 2] = color[0]; // R
		bgra[offset + 3] = color[3]; // A
	};

	// Monitor bezel, with the four corners knocked off for a softer look.
	for y in 3..=22 {
		for x in 2..=29 {
			if (x == 2 || x == 29) && (y == 3 || y == 22) {
				continue;
			}
			put(x, y, BEZEL);
		}
	}

	// A one-pixel highlight along the top edge of the bezel.
	for x in 3..=28 {
		put(x, 3, BEZEL_EDGE);
	}

	// Screen, with a simple vertical blue gradient.
	for y in 5..=20 {
		let t = (y - 5) as f32 / 15.0;
		let color = [
			lerp(SCREEN_TOP[0], SCREEN_BOTTOM[0], t),
			lerp(SCREEN_TOP[1], SCREEN_BOTTOM[1], t),
			lerp(SCREEN_TOP[2], SCREEN_BOTTOM[2], t),
			255,
		];
		for x in 4..=27 {
			put(x, y, color);
		}
	}

	// Two opposing arrows on the screen: "switch input".
	for x in 9..=21 {
		put(x, 10, GLYPH);
	}
	for (x, y) in [(9, 10), (10, 9), (10, 11)] {
		put(x, y, GLYPH);
	}
	for x in 10..=22 {
		put(x, 15, GLYPH);
	}
	for (x, y) in [(22, 15), (21, 14), (21, 16)] {
		put(x, y, GLYPH);
	}

	// Stand and base.
	for y in 23..=26 {
		for x in 14..=17 {
			put(x, y, BEZEL);
		}
	}
	for y in 27..=28 {
		for x in 9..=22 {
			put(x, y, BEZEL);
		}
	}

	// Little activity LED on the bezel.
	for x in 25..=26 {
		put(x, 21, LED);
	}

	drop(put);

	let mut mask = [0u8; (SIZE / 8) * SIZE];
	for y in 0..SIZE {
		for x in 0..SIZE {
			if opaque[y * SIZE + x] {
				continue;
			}
			mask[y * (SIZE / 8) + x / 8] |= 0x80 >> (x % 8);
		}
	}

	let icon = CreateIcon(
		hinstance,
		SIZE as i32,
		SIZE as i32,
		1,
		32,
		mask.as_ptr(),
		bgra.as_ptr(),
	);
	if icon.is_null() {
		None
	} else {
		Some(icon)
	}
}

/// Destroy an icon created by [`create`].
pub unsafe fn destroy(icon: HICON) {
	if !icon.is_null() {
		DestroyIcon(icon);
	}
}

fn lerp(from: u8, to: u8, amount: f32) -> u8 {
	(from as f32 + (to as f32 - from as f32) * amount).round() as u8
}
