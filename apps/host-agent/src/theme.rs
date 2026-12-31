//! Windows app-theme detection and dark/light palette.

use std::ffi::c_void;
use std::sync::OnceLock;

const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

pub struct Palette {
    pub window_bg: u32,
    pub label_fg: u32,
    pub edit_bg: u32,
    pub edit_fg: u32,
    pub button_bg: u32,
    pub button_pressed: u32,
    pub button_border: u32,
    pub button_fg: u32,
    pub disabled_fg: u32,
    pub checkbox_bg: u32,
    pub checkbox_border: u32,
    pub accent: u32,
    pub accent_fg: u32,
    pub focus: u32,
}

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    (red as u32) | ((green as u32) << 8) | ((blue as u32) << 16)
}

const DARK: Palette = Palette {
    window_bg: rgb(30, 30, 33),
    label_fg: rgb(238, 238, 242),
    edit_bg: rgb(43, 43, 48),
    edit_fg: rgb(238, 238, 242),
    button_bg: rgb(52, 52, 58),
    button_pressed: rgb(72, 72, 80),
    button_border: rgb(98, 98, 108),
    button_fg: rgb(240, 240, 244),
    disabled_fg: rgb(132, 132, 142),
    checkbox_bg: rgb(43, 43, 48),
    checkbox_border: rgb(126, 126, 138),
    accent: rgb(76, 194, 255),
    accent_fg: rgb(14, 24, 32),
    focus: rgb(204, 204, 214),
};

const LIGHT: Palette = Palette {
    window_bg: rgb(255, 255, 255),
    label_fg: rgb(28, 28, 31),
    edit_bg: rgb(255, 255, 255),
    edit_fg: rgb(28, 28, 31),
    button_bg: rgb(244, 244, 246),
    button_pressed: rgb(225, 225, 230),
    button_border: rgb(190, 190, 197),
    button_fg: rgb(28, 28, 31),
    disabled_fg: rgb(130, 130, 136),
    checkbox_bg: rgb(255, 255, 255),
    checkbox_border: rgb(110, 110, 118),
    accent: rgb(0, 103, 192),
    accent_fg: rgb(255, 255, 255),
    focus: rgb(35, 35, 38),
};

static DARK_MODE: OnceLock<bool> = OnceLock::new();

pub fn is_dark() -> bool {
    *DARK_MODE.get_or_init(read_windows_app_theme)
}

pub fn palette() -> &'static Palette {
    if is_dark() { &DARK } else { &LIGHT }
}

fn read_windows_app_theme() -> bool {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value_name = wide("AppsUseLightTheme");
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let hkey_current_user = 0x8000_0001u32 as i32 as isize as *mut c_void;
    let result = unsafe {
        RegGetValueW(
            hkey_current_user,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    result == 0 && value == 0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Applies the immersive dark/light title bar when the OS supports it.
pub fn apply_titlebar(hwnd: *mut c_void) {
    let value: i32 = i32::from(is_dark());
    let data = (&value as *const i32).cast::<c_void>();
    unsafe {
        if DwmSetWindowAttribute(hwnd, 20, data, std::mem::size_of::<i32>() as u32) != 0 {
            let _ = DwmSetWindowAttribute(hwnd, 19, data, std::mem::size_of::<i32>() as u32);
        }
    }
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: *mut c_void,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        value_type: *mut u32,
        data: *mut c_void,
        data_size: *mut u32,
    ) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        attribute: u32,
        value: *const c_void,
        value_size: u32,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_layout_is_blue_green_red() {
        assert_eq!(rgb(0x12, 0x34, 0x56), 0x0056_3412);
    }
}
