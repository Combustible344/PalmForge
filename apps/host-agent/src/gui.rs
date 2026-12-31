use crate::SharedUiState;
use crate::clipboard_runtime::{self, ClipboardView, HostSettings};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Cursor};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

const VBCABLE_ZIP: &[u8] =
    include_bytes!("../resources/vbcable/VBCABLE_Driver_Pack46.zip");
const APP_ICON: &[u8] = include_bytes!("../resources/palmforge.ico");

static UI_STATE: OnceLock<SharedUiState> = OnceLock::new();
static STATUS_LABEL: AtomicIsize = AtomicIsize::new(0);
static ADDRESS_LABEL: AtomicIsize = AtomicIsize::new(0);
static DEVICE_LABEL: AtomicIsize = AtomicIsize::new(0);
static INSTALL_HINT_LABEL: AtomicIsize = AtomicIsize::new(0);
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TRAY_ADDED: AtomicBool = AtomicBool::new(false);
static MAIN_CLIPBOARD_STATUS_LABEL: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_WINDOW: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_STATUS_LABEL: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_SERVICE_EDIT: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_ROOM_EDIT: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_DEVICE_EDIT: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_ENABLED_CHECK: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_LISTBOX: AtomicIsize = AtomicIsize::new(0);
static CLIPBOARD_LIST_SIGNATURE: Mutex<Option<String>> = Mutex::new(None);
static CLIPBOARD_ENTRY_IDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

type Hwnd = *mut c_void;
type Hinstance = *mut c_void;
type Hmenu = *mut c_void;
type Hicon = *mut c_void;
type Hcursor = *mut c_void;
type Hbrush = *mut c_void;
type Hfont = *mut c_void;
type Hdc = *mut c_void;

const WS_OVERLAPPED: u32 = 0x0000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;

const SS_LEFT: u32 = 0x0000_0000;
const SS_NOPREFIX: u32 = 0x0000_0080;
const BS_PUSHBUTTON: u32 = 0x0000_0000;
const BS_DEFPUSHBUTTON: u32 = 0x0000_0001;
const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
const ES_AUTOHSCROLL: u32 = 0x0000_0080;
const LBS_NOTIFY: u32 = 0x0000_0001;
const LBS_NOINTEGRALHEIGHT: u32 = 0x0000_0100;

const SW_SHOW: i32 = 5;
const SW_HIDE: i32 = 0;
const SW_RESTORE: i32 = 9;
const WM_SETFONT: u32 = 0x0030;
const WM_COMMAND: u32 = 0x0111;
const WM_TIMER: u32 = 0x0113;
const WM_CLOSE: u32 = 0x0010;
const WM_DESTROY: u32 = 0x0002;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_NULL: u32 = 0x0000;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_TRAY_CALLBACK: u32 = 0x8000 + 1;

const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_SETCURSEL: u32 = 0x0186;
const LB_GETCURSEL: u32 = 0x0188;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: isize = 1;

const MB_OK: u32 = 0x0000_0000;
const MB_ICONERROR: u32 = 0x0000_0010;
const MB_ICONINFORMATION: u32 = 0x0000_0040;
const MB_ICONQUESTION: u32 = 0x0000_0020;
const MB_YESNO: u32 = 0x0000_0004;
const IDYES: isize = 6;

const ID_INSTALL: usize = 1001;
const ID_SOUND_SETTINGS: usize = 1002;
const ID_EXIT: usize = 1003;
const ID_CLIPBOARD_OPEN: usize = 1004;
const ID_TRAY_OPEN: usize = 2001;
const ID_TRAY_EXIT: usize = 2002;
const TIMER_ID: usize = 1;

const ID_CB_APPLY: usize = 3001;
const ID_CB_COPY_SELECTED: usize = 3002;
const ID_CB_DELETE_SELECTED: usize = 3003;
const ID_CB_CLEAR: usize = 3004;
const ID_CB_CLOSE: usize = 3005;
const ID_CB_LISTBOX: usize = 3006;

const SM_CXICON: i32 = 11;
const SM_CXSMICON: i32 = 49;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;
const NIF_INFO: u32 = 0x0000_0010;
const NIIF_INFO: u32 = 0x0000_0001;
const TRAY_ID: u32 = 1;

const MF_STRING: u32 = 0x0000_0000;
const MF_SEPARATOR: u32 = 0x0000_0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;

const COLOR_WINDOW: i32 = 5;
const TRANSPARENT: i32 = 1;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    l_private: u32,
}

#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: Hwnd,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: Hicon,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: [u8; 16],
    h_balloon_icon: Hicon,
}

type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<WndProc>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Hinstance,
    h_icon: Hicon,
    h_cursor: Hcursor,
    hbr_background: Hbrush,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: Hicon,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(class: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Hwnd,
        menu: Hmenu,
        instance: Hinstance,
        param: *mut c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
    fn UpdateWindow(hwnd: Hwnd) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(exit_code: i32);
    fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, text: *mut u16, max_count: i32) -> i32;
    fn SetTimer(hwnd: Hwnd, id: usize, elapse: u32, timer_proc: *const c_void) -> usize;
    fn LoadCursorW(instance: Hinstance, cursor_name: *const u16) -> Hcursor;
    fn LoadIconW(instance: Hinstance, icon_name: *const u16) -> Hicon;
    fn GetSysColorBrush(index: i32) -> Hbrush;
    fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, flags: u32) -> i32;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn GetDpiForSystem() -> u32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    fn CreateIconFromResourceEx(
        data: *const u8,
        size: u32,
        is_icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Hicon;
    fn DestroyIcon(icon: Hicon) -> i32;
    fn CreatePopupMenu() -> Hmenu;
    fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> i32;
    fn DestroyMenu(menu: Hmenu) -> i32;
    fn TrackPopupMenu(
        menu: Hmenu,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const c_void,
    ) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face_name: *const u16,
    ) -> Hfont;
    fn DeleteObject(object: *mut c_void) -> i32;
    fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: Hwnd,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_command: i32,
    ) -> Hinstance;
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_wide<const N: usize>(buffer: &mut [u16; N], text: &str) {
    buffer.fill(0);
    for (slot, unit) in buffer
        .iter_mut()
        .take(N.saturating_sub(1))
        .zip(text.encode_utf16())
    {
        *slot = unit;
    }
}

fn load_app_icon(desired: i32) -> Hicon {
    if APP_ICON.len() < 6 {
        return std::ptr::null_mut();
    }
    let count = u16::from_le_bytes([APP_ICON[4], APP_ICON[5]]) as usize;
    let mut best: Option<(i32, &[u8])> = None;
    for index in 0..count {
        let entry = 6 + index * 16;
        if entry + 16 > APP_ICON.len() {
            break;
        }
        let width = if APP_ICON[entry] == 0 {
            256
        } else {
            APP_ICON[entry] as i32
        };
        let length = u32::from_le_bytes(
            APP_ICON[entry + 8..entry + 12]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let offset = u32::from_le_bytes(
            APP_ICON[entry + 12..entry + 16]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let Some(end) = offset.checked_add(length) else {
            continue;
        };
        if end > APP_ICON.len() || length < 4 {
            continue;
        }
        let data = &APP_ICON[offset..end];
        // The bundled ICO stores uncompressed DIB entries; a PNG entry would
        // begin with the PNG signature instead of BITMAPINFOHEADER size 40.
        if u32::from_le_bytes(data[0..4].try_into().unwrap_or([0; 4])) != 40 {
            continue;
        }
        let replace = match best {
            Some((best_width, _)) => {
                (width - desired).abs() < (best_width - desired).abs()
            }
            None => true,
        };
        if replace {
            best = Some((width, data));
        }
    }
    let Some((_, data)) = best else {
        return std::ptr::null_mut();
    };
    unsafe {
        CreateIconFromResourceEx(
            data.as_ptr(),
            data.len() as u32,
            1,
            0x0003_0000,
            desired,
            desired,
            0,
        )
    }
}

fn tray_data(hwnd: Hwnd) -> NotifyIconDataW {
    let mut data: NotifyIconDataW = unsafe { std::mem::zeroed() };
    data.cb_size = size_of::<NotifyIconDataW>() as u32;
    data.hwnd = hwnd;
    data.u_id = TRAY_ID;
    data.u_callback_message = WM_TRAY_CALLBACK;
    data
}

fn add_tray_icon(hwnd: Hwnd, icon: Hicon, tip: &str) -> bool {
    MAIN_WINDOW.store(hwnd as isize, Ordering::Relaxed);
    TRAY_ICON.store(icon as isize, Ordering::Relaxed);
    if icon.is_null() {
        return false;
    }
    let mut data = tray_data(hwnd);
    data.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.h_icon = icon;
    write_wide(&mut data.sz_tip, tip);
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
    TRAY_ADDED.store(added, Ordering::Relaxed);
    added
}

fn update_tray_tip(tip: &str) -> bool {
    if !TRAY_ADDED.load(Ordering::Relaxed) {
        return false;
    }
    let hwnd = MAIN_WINDOW.load(Ordering::Relaxed) as Hwnd;
    if hwnd.is_null() {
        return false;
    }
    let mut data = tray_data(hwnd);
    data.u_flags = NIF_TIP;
    write_wide(&mut data.sz_tip, tip);
    let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 };
    if ok {
        return true;
    }
    // The taskbar can be restarted by Explorer; re-add the icon in that case.
    data.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.h_icon = TRAY_ICON.load(Ordering::Relaxed) as Hicon;
    let readded = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
    TRAY_ADDED.store(readded, Ordering::Relaxed);
    readded
}

fn remove_tray_icon() {
    if !TRAY_ADDED.swap(false, Ordering::Relaxed) {
        return;
    }
    let hwnd = MAIN_WINDOW.load(Ordering::Relaxed) as Hwnd;
    if hwnd.is_null() {
        return;
    }
    let mut data = tray_data(hwnd);
    data.u_flags = 0;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

fn show_tray_balloon(title: &str, message: &str) {
    if !TRAY_ADDED.load(Ordering::Relaxed) {
        return;
    }
    let hwnd = MAIN_WINDOW.load(Ordering::Relaxed) as Hwnd;
    if hwnd.is_null() {
        return;
    }
    let mut data = tray_data(hwnd);
    data.u_flags = NIF_INFO;
    write_wide(&mut data.sz_info_title, title);
    write_wide(&mut data.sz_info, message);
    data.dw_info_flags = NIIF_INFO;
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

unsafe fn restore_window(hwnd: Hwnd) {
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

unsafe fn show_tray_menu(hwnd: Hwnd) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let open = wide("打开控制面板");
        let exit = wide("退出 PalmForge");
        AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN, open.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, exit.as_ptr());

        let mut point = Point { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        match command as usize {
            ID_TRAY_OPEN => restore_window(hwnd),
            ID_TRAY_EXIT => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

fn set_label(handle: &AtomicIsize, text: &str) {
    let raw = handle.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    let text = wide(text);
    unsafe {
        SetWindowTextW(raw as Hwnd, text.as_ptr());
    }
}

unsafe fn message_box(owner: Hwnd, text: &str, caption: &str, flags: u32) -> i32 {
    let text = wide(text);
    let caption = wide(caption);
    unsafe {
        MessageBoxW(owner, text.as_ptr(), caption.as_ptr(), flags)
    }
}

pub fn show_error(message: &str) {
    unsafe {
        message_box(std::ptr::null_mut(), message, "PalmForge", MB_OK | MB_ICONERROR);
    }
}

unsafe fn make_label(
    instance: Hinstance,
    parent: Hwnd,
    text: &str,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: Hfont,
) -> Hwnd {
    let class_name = wide("STATIC");
    let text = wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT | SS_NOPREFIX,
            x,
            y,
            width,
            height,
            parent,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

unsafe fn make_button(
    instance: Hinstance,
    parent: Hwnd,
    text: &str,
    id: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: Hfont,
    default_button: bool,
) -> Hwnd {
    let class_name = wide("BUTTON");
    let text = wide(text);
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | if default_button {
            BS_DEFPUSHBUTTON
        } else {
            BS_PUSHBUTTON
        };
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            text.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            parent,
            id as Hmenu,
            instance,
            std::ptr::null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

unsafe fn make_edit(
    instance: Hinstance,
    parent: Hwnd,
    text: &str,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: Hfont,
) -> Hwnd {
    let class_name = wide("EDIT");
    let text = wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class_name.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
            x,
            y,
            width,
            height,
            parent,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

unsafe fn make_checkbox(
    instance: Hinstance,
    parent: Hwnd,
    text: &str,
    id: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: Hfont,
) -> Hwnd {
    let class_name = wide("BUTTON");
    let text = wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
            x,
            y,
            width,
            height,
            parent,
            id as Hmenu,
            instance,
            std::ptr::null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

unsafe fn make_listbox(
    instance: Hinstance,
    parent: Hwnd,
    id: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: Hfont,
) -> Hwnd {
    let class_name = wide("LISTBOX");
    let empty = wide("");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class_name.as_ptr(),
            empty.as_ptr(),
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | LBS_NOTIFY
                | LBS_NOINTEGRALHEIGHT,
            x,
            y,
            width,
            height,
            parent,
            id as Hmenu,
            instance,
            std::ptr::null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

fn get_control_text(handle: &AtomicIsize) -> String {
    let raw = handle.load(Ordering::Relaxed);
    if raw == 0 {
        return String::new();
    }
    let mut buffer = [0u16; 1024];
    let length = unsafe { GetWindowTextW(raw as Hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn set_control_text(handle: &AtomicIsize, text: &str) {
    let raw = handle.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    let text = wide(text);
    unsafe {
        SetWindowTextW(raw as Hwnd, text.as_ptr());
    }
}

fn main_clipboard_summary(view: &ClipboardView) -> String {
    if !view.enabled {
        "共享剪贴板：未启用".to_string()
    } else if view.connected {
        format!("共享剪贴板：已连接 · 容器 {} 条", view.entries.len())
    } else {
        format!("共享剪贴板：{}", view.status)
    }
}

fn populate_clipboard_fields() {
    let settings = clipboard_runtime::current_settings();
    set_control_text(&CLIPBOARD_SERVICE_EDIT, &settings.clipboard_service);
    set_control_text(&CLIPBOARD_ROOM_EDIT, &settings.clipboard_room);
    set_control_text(&CLIPBOARD_DEVICE_EDIT, &settings.clipboard_device);
    let check = CLIPBOARD_ENABLED_CHECK.load(Ordering::Relaxed);
    if check != 0 {
        unsafe {
            SendMessageW(
                check as Hwnd,
                BM_SETCHECK,
                if settings.clipboard_enabled {
                    BST_CHECKED as usize
                } else {
                    0
                },
                0,
            );
        }
    }
}

fn refresh_clipboard_window(view: &ClipboardView, force_list: bool) {
    if CLIPBOARD_WINDOW.load(Ordering::Relaxed) == 0 {
        return;
    }
    let status = if !view.enabled {
        "未启用。勾选启用并填写服务者地址后，主机才会启动独立剪贴板模块。".to_string()
    } else if view.connected {
        let names = if view.client_names.is_empty() {
            "无".to_string()
        } else {
            view.client_names.join("、")
        };
        format!(
            "已连接服务者 {} · 房间 {} · 在线 {} 台（{}）· 容器 {} 条",
            view.service,
            view.room,
            view.client_names.len(),
            names,
            view.entries.len()
        )
    } else {
        format!(
            "{} · 服务者 {} · 房间 {}",
            view.status, view.service, view.room
        )
    };
    set_label(&CLIPBOARD_STATUS_LABEL, &status);

    let id_join = view
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect::<Vec<_>>()
        .join("\u{1f}");
    let signature = format!(
        "{}|{}|{}|{}|{}|{}",
        view.enabled,
        view.connected,
        view.service,
        view.room,
        view.entries.len(),
        id_join
    );
    let changed = {
        let mut previous = CLIPBOARD_LIST_SIGNATURE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !force_list && previous.as_deref() == Some(signature.as_str()) {
            false
        } else {
            *previous = Some(signature);
            true
        }
    };
    if !changed {
        return;
    }
    let listbox = CLIPBOARD_LISTBOX.load(Ordering::Relaxed);
    if listbox == 0 {
        return;
    }
    let previous_id = {
        let ids = CLIPBOARD_ENTRY_IDS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let selected = unsafe { SendMessageW(listbox as Hwnd, LB_GETCURSEL, 0, 0) };
        if selected >= 0 {
            ids.get(selected as usize).cloned()
        } else {
            None
        }
    };

    unsafe {
        SendMessageW(listbox as Hwnd, LB_RESETCONTENT, 0, 0);
    }
    let mut ids = Vec::with_capacity(view.entries.len());
    for entry in &view.entries {
        let kind = match entry.kind.as_str() {
            "text" => "[文本]",
            "image" => "[图片]",
            _ => "[其他]",
        };
        let origin = if entry.origin_name.trim().is_empty() {
            &entry.origin_id
        } else {
            &entry.origin_name
        };
        let row = format!(
            "{} {}{}    — {}",
            if entry.is_head { "▶" } else { " " },
            kind,
            if entry.kind == "text" || entry.kind == "image" {
                format!(" {}", entry.preview)
            } else {
                format!(" {}", entry.mime)
            },
            origin
        );
        ids.push(entry.id.clone());
        let row = wide(&row);
        unsafe {
            SendMessageW(
                listbox as Hwnd,
                LB_ADDSTRING,
                0,
                row.as_ptr() as isize,
            );
        }
    }
    *CLIPBOARD_ENTRY_IDS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = ids.clone();
    if let Some(previous_id) = previous_id {
        if let Some(index) = ids.iter().position(|id| id == &previous_id) {
            unsafe {
                SendMessageW(listbox as Hwnd, LB_SETCURSEL, index, 0);
            }
        }
    }
}

fn show_clipboard_window() {
    let window = CLIPBOARD_WINDOW.load(Ordering::Relaxed);
    if window == 0 {
        return;
    }
    populate_clipboard_fields();
    let view = clipboard_runtime::view();
    refresh_clipboard_window(&view, true);
    unsafe {
        ShowWindow(window as Hwnd, SW_SHOW);
        SetForegroundWindow(window as Hwnd);
    }
}

fn show_information(owner: Hwnd, message: &str) {
    unsafe {
        message_box(owner, message, "共享剪贴板", MB_OK | MB_ICONINFORMATION);
    }
}

fn show_clipboard_error(owner: Hwnd, message: &str) {
    unsafe {
        message_box(owner, message, "共享剪贴板", MB_OK | MB_ICONERROR);
    }
}

fn selected_entry_id() -> Option<String> {
    let listbox = CLIPBOARD_LISTBOX.load(Ordering::Relaxed);
    if listbox == 0 {
        return None;
    }
    let index = unsafe { SendMessageW(listbox as Hwnd, LB_GETCURSEL, 0, 0) };
    if index < 0 {
        return None;
    }
    let ids = CLIPBOARD_ENTRY_IDS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    ids.get(index as usize).cloned()
}

fn copy_selected_clipboard_entry(owner: Hwnd) {
    let Some(id) = selected_entry_id() else {
        show_information(owner, "请先在共享容器列表中选择一个条目。");
        return;
    };
    if let Err(error) = clipboard_runtime::select_entry(&id) {
        show_clipboard_error(owner, &error);
    }
}

fn delete_selected_clipboard_entry(owner: Hwnd) {
    let Some(id) = selected_entry_id() else {
        show_information(owner, "请先在共享容器列表中选择一个条目。");
        return;
    };
    let answer = unsafe {
        message_box(
            owner,
            "删除选中的共享条目？\n删除会同步给房间内的所有设备。",
            "共享剪贴板",
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer != IDYES as i32 {
        return;
    }
    if let Err(error) = clipboard_runtime::delete_entry(&id) {
        show_clipboard_error(owner, &error);
    }
}

fn clear_shared_clipboard(owner: Hwnd) {
    let answer = unsafe {
        message_box(
            owner,
            "清空共享容器中的全部条目？\n清空会同步给房间内的所有设备，且无法恢复。",
            "共享剪贴板",
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer != IDYES as i32 {
        return;
    }
    if let Err(error) = clipboard_runtime::clear() {
        show_clipboard_error(owner, &error);
    }
}

fn apply_clipboard_settings(owner: Hwnd) {
    let enabled = CLIPBOARD_ENABLED_CHECK.load(Ordering::Relaxed);
    let enabled = enabled != 0
        && unsafe { SendMessageW(enabled as Hwnd, BM_GETCHECK, 0, 0) } == BST_CHECKED;
    let settings = HostSettings {
        clipboard_enabled: enabled,
        clipboard_service: get_control_text(&CLIPBOARD_SERVICE_EDIT),
        clipboard_room: get_control_text(&CLIPBOARD_ROOM_EDIT),
        clipboard_device: get_control_text(&CLIPBOARD_DEVICE_EDIT),
    };
    match clipboard_runtime::apply_settings(settings) {
        Ok(()) => {
            populate_clipboard_fields();
            let view = clipboard_runtime::view();
            refresh_clipboard_window(&view, true);
        }
        Err(error) => show_clipboard_error(owner, &error),
    }
}

unsafe extern "system" fn window_proc_clipboard(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_CB_APPLY => {
                    apply_clipboard_settings(hwnd);
                    0
                }
                ID_CB_COPY_SELECTED => {
                    copy_selected_clipboard_entry(hwnd);
                    0
                }
                ID_CB_DELETE_SELECTED => {
                    delete_selected_clipboard_entry(hwnd);
                    0
                }
                ID_CB_CLEAR => {
                    clear_shared_clipboard(hwnd);
                    0
                }
                ID_CB_CLOSE => {
                    unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    0
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CTLCOLORSTATIC => {
            unsafe {
                SetBkMode(wparam as Hdc, TRANSPARENT);
            }
            unsafe { GetSysColorBrush(COLOR_WINDOW) as isize }
        }
        WM_CLOSE => {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn create_clipboard_window(
    instance: Hinstance,
    owner: Hwnd,
    font_title: Hfont,
    font_body: Hfont,
    font_body_bold: Hfont,
    font_small: Hfont,
    font_button: Hfont,
    scale: f32,
) -> Result<Hwnd, String> {
    let s = |value: i32| -> i32 { (value as f32 * scale).round() as i32 };
    let class_name = wide("PalmForgeClipboardUi");
    let class = WndClassExW {
        cb_size: size_of::<WndClassExW>() as u32,
        style: 0,
        lpfn_wnd_proc: Some(window_proc_clipboard),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: instance,
        h_icon: std::ptr::null_mut(),
        h_cursor: std::ptr::null_mut(),
        hbr_background: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpsz_menu_name: std::ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: std::ptr::null_mut(),
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        return Err("RegisterClassExW 失败".to_string());
    }
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut rect = Rect {
        left: 0,
        top: 0,
        right: s(660),
        bottom: s(560),
    };
    unsafe {
        AdjustWindowRectEx(&mut rect, style, 0, 0);
    }
    let window_width = rect.right - rect.left;
    let window_height = rect.bottom - rect.top;
    let x = (unsafe { GetSystemMetrics(0) } - window_width) / 2;
    let y = (unsafe { GetSystemMetrics(1) } - window_height) / 2;
    let title = wide("PalmForge · 共享剪贴板");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            window_width,
            window_height,
            owner,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW 失败（共享剪贴板窗口）".to_string());
    }

    let left = s(28);
    let content_width = s(604);
    unsafe {
        make_label(
            instance,
            hwnd,
            "共享剪贴板",
            left,
            s(16),
            content_width,
            s(34),
            font_title,
        );
        make_label(
            instance,
            hwnd,
            "独立模块 · 房间容器按加入顺序合并；新复制插到最前；事件广播，不轮询。",
            left,
            s(50),
            content_width,
            s(22),
            font_small,
        );
    }
    let status = unsafe {
        make_label(
            instance,
            hwnd,
            "未启用",
            left,
            s(76),
            content_width,
            s(38),
            font_body,
        )
    };
    CLIPBOARD_STATUS_LABEL.store(status as isize, Ordering::Relaxed);

    unsafe {
        make_label(
            instance,
            hwnd,
            "服务者地址",
            left,
            s(128),
            s(72),
            s(22),
            font_small,
        );
    }
    let service = unsafe {
        make_edit(
            instance,
            hwnd,
            "",
            s(100),
            s(122),
            s(158),
            s(26),
            font_body,
        )
    };
    CLIPBOARD_SERVICE_EDIT.store(service as isize, Ordering::Relaxed);
    unsafe {
        make_label(
            instance,
            hwnd,
            "房间",
            s(270),
            s(128),
            s(36),
            s(22),
            font_small,
        );
    }
    let room = unsafe {
        make_edit(
            instance,
            hwnd,
            "",
            s(306),
            s(122),
            s(80),
            s(26),
            font_body,
        )
    };
    CLIPBOARD_ROOM_EDIT.store(room as isize, Ordering::Relaxed);
    unsafe {
        make_label(
            instance,
            hwnd,
            "设备名",
            s(398),
            s(128),
            s(50),
            s(22),
            font_small,
        );
    }
    let device = unsafe {
        make_edit(
            instance,
            hwnd,
            "",
            s(450),
            s(122),
            s(100),
            s(26),
            font_body,
        )
    };
    CLIPBOARD_DEVICE_EDIT.store(device as isize, Ordering::Relaxed);

    let enabled = unsafe {
        make_checkbox(
            instance,
            hwnd,
            "随主机启动剪贴板模块",
            ID_CB_CLOSE + 100,
            left,
            s(156),
            s(260),
            s(28),
            font_body,
        )
    };
    CLIPBOARD_ENABLED_CHECK.store(enabled as isize, Ordering::Relaxed);
    unsafe {
        make_button(
            instance,
            hwnd,
            "保存并应用",
            ID_CB_APPLY,
            s(486),
            s(152),
            s(146),
            s(32),
            font_button,
            true,
        );
        make_label(
            instance,
            hwnd,
            "启用后主机会按需启动独立 Windows 客户端；关闭时不会访问系统剪贴板。",
            left,
            s(186),
            content_width,
            s(22),
            font_small,
        );
        make_label(
            instance,
            hwnd,
            "共享容器 · 最新在前（选中条目后可复制到本机或删除）",
            left,
            s(212),
            content_width,
            s(24),
            font_body_bold,
        );
    }
    let listbox = unsafe {
        make_listbox(
            instance,
            hwnd,
            ID_CB_LISTBOX,
            left,
            s(240),
            content_width,
            s(196),
            font_small,
        )
    };
    CLIPBOARD_LISTBOX.store(listbox as isize, Ordering::Relaxed);
    unsafe {
        make_button(
            instance,
            hwnd,
            "复制到电脑剪贴板",
            ID_CB_COPY_SELECTED,
            left,
            s(446),
            s(160),
            s(34),
            font_button,
            false,
        );
        make_button(
            instance,
            hwnd,
            "删除选中条目",
            ID_CB_DELETE_SELECTED,
            s(196),
            s(446),
            s(146),
            s(34),
            font_button,
            false,
        );
        make_button(
            instance,
            hwnd,
            "清空容器",
            ID_CB_CLEAR,
            s(350),
            s(446),
            s(110),
            s(34),
            font_button,
            false,
        );
        make_button(
            instance,
            hwnd,
            "关闭窗口",
            ID_CB_CLOSE,
            s(468),
            s(446),
            s(164),
            s(34),
            font_button,
            false,
        );
        make_label(
            instance,
            hwnd,
            "复制历史条目只会写入本机剪贴板，不会在容器中新增条目；删除/清空会同步到房间内所有设备。",
            left,
            s(494),
            content_width,
            s(40),
            font_small,
        );
    }
    populate_clipboard_fields();
    Ok(hwnd)
}

unsafe fn update_labels() {
    let Some(shared) = UI_STATE.get() else {
        return;
    };
    let (ip, port, mode, phone, mic_active) = {
        let state = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            state.ip.clone(),
            state.port,
            state.mode.clone(),
            state.connected_phone.clone(),
            state.mic_active,
        )
    };

    let phone_text = match &phone {
        Some(name) => format!("手机：已连接（{name}）"),
        None => "手机：等待连接…".to_string(),
    };
    let mic_text = if mic_active { "录音中" } else { "未开启" };
    set_label(
        &STATUS_LABEL,
        &format!("{phone_text}  ·  {mode}  ·  麦克风：{mic_text}"),
    );
    set_label(&ADDRESS_LABEL, &format!("连接地址：{ip}:{port}"));
    let tray_text = match &phone {
        Some(name) => format!("PalmForge · 已连接 {name} · 麦克风{mic_text}"),
        None => "PalmForge · 等待手机连接".to_string(),
    };
    update_tray_tip(&tray_text);

    let clipboard_view = clipboard_runtime::view();
    set_label(
        &MAIN_CLIPBOARD_STATUS_LABEL,
        &main_clipboard_summary(&clipboard_view),
    );
    refresh_clipboard_window(&clipboard_view, false);

    let device_text = match crate::audio::detect_cable_input() {
        Some(_) => {
            "虚拟麦克风：已就绪\n请让会议/聊天软件选择 CABLE Output 作为麦克风".to_string()
        }
        None => {
            "虚拟麦克风：未检测到 CABLE Input\n（仍可从扬声器/耳机监听；点击下方按钮一键安装）".to_string()
        }
    };
    set_label(&DEVICE_LABEL, &device_text);
}

unsafe extern "system" fn window_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        WM_TIMER => {
            unsafe {
                update_labels();
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_INSTALL => {
                    unsafe {
                        start_vb_cable_install(hwnd);
                    }
                    0
                }
                ID_SOUND_SETTINGS => {
                    unsafe {
                        open_sound_settings();
                    }
                    0
                }
                ID_CLIPBOARD_OPEN => {
                    show_clipboard_window();
                    0
                }
                ID_EXIT => {
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                    0
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CTLCOLORSTATIC => {
            unsafe {
                SetBkMode(wparam as Hdc, TRANSPARENT);
            }
            unsafe { GetSysColorBrush(COLOR_WINDOW) as isize }
        }
        WM_CLOSE => {
            let tray_available = TRAY_ADDED.load(Ordering::Relaxed);
            unsafe {
                let clipboard_window = CLIPBOARD_WINDOW.load(Ordering::Relaxed);
                if clipboard_window != 0 {
                    ShowWindow(clipboard_window as Hwnd, SW_HIDE);
                }
                if tray_available {
                    ShowWindow(hwnd, SW_HIDE);
                    show_tray_balloon(
                        "PalmForge 仍在运行",
                        "控制面板已隐藏到系统托盘。双击托盘图标可重新打开，右键托盘图标可退出。",
                    );
                } else {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_TRAY_CALLBACK => {
            let event = (lparam as usize & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => unsafe {
                    restore_window(hwnd);
                },
                WM_RBUTTONUP => unsafe {
                    show_tray_menu(hwnd);
                },
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            remove_tray_icon();
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn open_sound_settings() {
    let operation = wide("open");
    let target = wide("ms-settings:sound");
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
}

unsafe fn start_vb_cable_install(owner: Hwnd) {
    if crate::audio::detect_cable_input().is_some() {
        unsafe {
            message_box(
                owner,
                "已经检测到 CABLE Input，虚拟麦克风驱动已就绪，无需重复安装。",
                "PalmForge",
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return;
    }

    match extract_vb_cable() {
        Ok((setup, directory)) => match launch_elevated(&setup, &directory) {
            Ok(()) => {
                set_label(
                    &INSTALL_HINT_LABEL,
                    "已启动官方 VB-CABLE 安装向导（管理员）。\n请完成安装并重启电脑。\n重启后会议软件选择 CABLE Output。",
                );
            }
            Err(message) => {
                unsafe {
                    message_box(
                        owner,
                        &format!("无法启动 VB-CABLE 安装向导：\n{message}"),
                        "PalmForge",
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
        },
        Err(message) => {
            unsafe {
                message_box(
                    owner,
                    &format!("内置 VB-CABLE 包解压失败：\n{message}"),
                    "PalmForge",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }
}

fn extract_vb_cable() -> Result<(PathBuf, PathBuf), String> {
    let directory = std::env::temp_dir()
        .join("PalmForge")
        .join("VBCABLE_Driver_Pack46");
    fs::create_dir_all(&directory).map_err(|err| format!("创建目录失败：{err}"))?;

    let mut archive = zip::ZipArchive::new(Cursor::new(VBCABLE_ZIP))
        .map_err(|err| format!("打开内置 zip 失败：{err}"))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| format!("读取 zip 条目失败：{err}"))?;
        let Some(relative) = entry.enclosed_name().map(|path| path.to_path_buf()) else {
            continue;
        };
        let out_path = directory.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|err| format!("创建子目录失败：{err}"))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("创建子目录失败：{err}"))?;
        }
        let mut output =
            File::create(&out_path).map_err(|err| format!("写入 {} 失败：{err}", out_path.display()))?;
        io::copy(&mut entry, &mut output).map_err(|err| format!("解压失败：{err}"))?;
    }

    let setup = directory.join("VBCABLE_Setup_x64.exe");
    if !setup.is_file() {
        return Err("内置包中没有找到 VBCABLE_Setup_x64.exe".to_string());
    }
    Ok((setup, directory))
}

fn launch_elevated(setup: &Path, directory: &Path) -> Result<(), String> {
    let operation = wide("runas");
    let file = wide(&setup.to_string_lossy());
    let working_directory = wide(&directory.to_string_lossy());
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            working_directory.as_ptr(),
            SW_SHOW,
        )
    };
    let code = result as isize;
    if code <= 32 {
        Err(format!(
            "ShellExecuteW 返回 {code}（可能取消了 UAC，或当前账户没有管理员权限）"
        ))
    } else {
        Ok(())
    }
}

pub fn run(ui: SharedUiState) -> Result<(), String> {
    let _ = UI_STATE.set(ui);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(-4isize);
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let s = |value: i32| -> i32 { (value as f32 * scale).round() as i32 };

        let instance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("PalmForgeHostUi");
        let cursor = LoadCursorW(std::ptr::null_mut(), 32512usize as *const u16);
        let icon_small_size = GetSystemMetrics(SM_CXSMICON).max(16);
        let icon_big_size = GetSystemMetrics(SM_CXICON).max(32);
        let mut app_icon_small = load_app_icon(icon_small_size);
        let mut app_icon_big = load_app_icon(icon_big_size);
        let small_owned = !app_icon_small.is_null();
        let big_owned = !app_icon_big.is_null();
        if app_icon_small.is_null() || app_icon_big.is_null() {
            let fallback = LoadIconW(std::ptr::null_mut(), 32512usize as *const u16);
            if app_icon_small.is_null() {
                app_icon_small = fallback;
            }
            if app_icon_big.is_null() {
                app_icon_big = fallback;
            }
        }
        let class = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(window_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: app_icon_big,
            h_cursor: cursor,
            hbr_background: GetSysColorBrush(COLOR_WINDOW),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: app_icon_small,
        };
        if RegisterClassExW(&class) == 0 {
            return Err("RegisterClassExW 失败".to_string());
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: s(660),
            bottom: s(590),
        };
        AdjustWindowRectEx(&mut rect, style, 0, 0);
        let window_width = rect.right - rect.left;
        let window_height = rect.bottom - rect.top;
        let x = (GetSystemMetrics(0) - window_width) / 2;
        let y = (GetSystemMetrics(1) - window_height) / 2;
        let title = wide("PalmForge 主机端 · 控制面板");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            window_width,
            window_height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW 失败".to_string());
        }

        let face = wide("Microsoft YaHei UI");
        let font_title = CreateFontW(
            -s(26), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );
        let font_body = CreateFontW(
            -s(16), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );
        let font_body_bold = CreateFontW(
            -s(16), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );
        let font_small = CreateFontW(
            -s(13), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );
        let font_button = CreateFontW(
            -s(15), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );

        let left = s(28);
        let content_width = s(604);
        make_label(instance, hwnd, "PalmForge 主机端", left, s(22), content_width, s(38), font_title);
        make_label(
            instance,
            hwnd,
            "手机 → 电脑 · 触控板 / 键盘 / 麦克风",
            left,
            s(64),
            content_width,
            s(22),
            font_small,
        );
        let status = make_label(
            instance,
            hwnd,
            "手机：等待连接…",
            left,
            s(104),
            content_width,
            s(28),
            font_body,
        );
        STATUS_LABEL.store(status as isize, Ordering::Relaxed);

        let address = make_label(
            instance,
            hwnd,
            "连接地址：",
            left,
            s(140),
            content_width,
            s(24),
            font_body,
        );
        ADDRESS_LABEL.store(address as isize, Ordering::Relaxed);

        make_label(
            instance,
            hwnd,
            "虚拟麦克风（VB-CABLE）",
            left,
            s(188),
            content_width,
            s(24),
            font_body_bold,
        );
        let device = make_label(
            instance,
            hwnd,
            "正在检查虚拟音频设备…",
            left,
            s(218),
            content_width,
            s(56),
            font_body,
        );
        DEVICE_LABEL.store(device as isize, Ordering::Relaxed);

        make_button(
            instance,
            hwnd,
            "一键安装虚拟麦克风 (VB-CABLE)",
            ID_INSTALL,
            left,
            s(286),
            s(320),
            s(44),
            font_button,
            true,
        );
        let install_hint = make_label(
            instance,
            hwnd,
            "点击后启动官方安装向导\n（需要管理员权限 / UAC）。\n安装完成后请重启电脑。\n内置包不会被修改。",
            s(368),
            s(282),
            s(264),
            s(100),
            font_small,
        );
        INSTALL_HINT_LABEL.store(install_hint as isize, Ordering::Relaxed);

        make_button(
            instance,
            hwnd,
            "打开 Windows 声音输入设置",
            ID_SOUND_SETTINGS,
            left,
            s(404),
            s(300),
            s(38),
            font_button,
            false,
        );
        make_button(
            instance,
            hwnd,
            "退出程序",
            ID_EXIT,
            s(340),
            s(404),
            s(110),
            s(38),
            font_button,
            false,
        );
        make_label(
            instance,
            hwnd,
            "安装后：Windows 设置 → 系统 → 声音 → 输入，选择 CABLE Output (VB-Audio Virtual Cable)。",
            left,
            s(450),
            content_width,
            s(22),
            font_small,
        );
        make_label(
            instance,
            hwnd,
            "关闭窗口会隐藏到系统托盘；右键托盘图标可退出程序。",
            left,
            s(478),
            content_width,
            s(22),
            font_small,
        );
        make_button(
            instance,
            hwnd,
            "共享剪贴板设置与容器…",
            ID_CLIPBOARD_OPEN,
            left,
            s(510),
            s(300),
            s(38),
            font_button,
            false,
        );
        let clipboard_status = make_label(
            instance,
            hwnd,
            "共享剪贴板：未启用",
            s(342),
            s(514),
            s(290),
            s(44),
            font_small,
        );
        MAIN_CLIPBOARD_STATUS_LABEL.store(clipboard_status as isize, Ordering::Relaxed);

        match create_clipboard_window(
            instance,
            hwnd,
            font_title,
            font_body,
            font_body_bold,
            font_small,
            font_button,
            scale,
        ) {
            Ok(window) => {
                CLIPBOARD_WINDOW.store(window as isize, Ordering::Relaxed);
            }
            Err(error) => {
                eprintln!("[gui] {error}");
                show_error(&format!("无法创建共享剪贴板窗口：\n{error}"));
            }
        }

        let tray_icon = if app_icon_small.is_null() {
            app_icon_big
        } else {
            app_icon_small
        };
        if add_tray_icon(hwnd, tray_icon, "PalmForge") {
            println!("[gui] system tray icon added");
        } else {
            eprintln!("[gui] failed to add system tray icon");
        }
        update_labels();
        SetTimer(hwnd, TIMER_ID, 800, std::ptr::null());
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut message: Msg = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        remove_tray_icon();
        DeleteObject(font_title as *mut c_void);
        DeleteObject(font_body as *mut c_void);
        DeleteObject(font_body_bold as *mut c_void);
        DeleteObject(font_small as *mut c_void);
        DeleteObject(font_button as *mut c_void);
        if small_owned {
            DestroyIcon(app_icon_small);
        }
        if big_owned {
            DestroyIcon(app_icon_big);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_vb_cable_pack_extracts() {
        let (setup, directory) = extract_vb_cable().expect("extract embedded VB-CABLE");
        assert!(setup.is_file(), "missing {}", setup.display());
        assert!(directory.join("readme.txt").is_file());
        assert!(directory.join("vbMmeCable64_win10.inf").is_file());
    }

    #[test]
    fn embedded_app_icon_loads_and_tray_layout_matches_windows() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            size_of::<NotifyIconDataW>(),
            976,
            "NOTIFYICONDATAW must match the Win64 structure size"
        );
        let icon = load_app_icon(32);
        assert!(!icon.is_null(), "embedded ICO must decode to an HICON");
        assert_ne!(unsafe { DestroyIcon(icon) }, 0);
    }
}
