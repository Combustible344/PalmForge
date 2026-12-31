//! Win32 clipboard primitives and the event-driven clipboard listener.
//!
//! Reading follows the same priority as PalmForge's earlier clipboard bridge:
//! text first, then an image supplied as `PNG` or `CF_DIB`.  Images are always
//! normalized to PNG when they enter the container.

use super::{handle_local_content, AgentShared};

#[derive(Debug)]
pub(crate) enum ClipboardContent {
    Empty,
    Text(String),
    Image(Vec<u8>),
}

#[cfg(windows)]
mod platform {
    use super::{handle_local_content, AgentShared, ClipboardContent};
    use std::ffi::c_void;
    use std::io;
    use std::mem::size_of;
    use std::ptr::{copy_nonoverlapping, null_mut};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hmenu = *mut c_void;

    const WM_CLOSE: u32 = 0x0010;
    const WM_CLIPBOARDUPDATE: u32 = 0x031D;
    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;
    const MAX_IMAGE_DIMENSION: u32 = 16_384;
    const MAX_IMAGE_PIXELS: u64 = 40_000_000;
    const MAX_CLIPBOARD_BLOB_BYTES: usize = 256 * 1024 * 1024;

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
        fn UnregisterClassW(class_name: *const u16, instance: Hinstance) -> i32;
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
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
        fn AddClipboardFormatListener(hwnd: Hwnd) -> i32;
        fn RemoveClipboardFormatListener(hwnd: Hwnd) -> i32;
        fn GetClipboardSequenceNumber() -> u32;
        fn OpenClipboard(hwnd: Hwnd) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, memory: *mut c_void) -> *mut c_void;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(memory: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(memory: *mut c_void) -> i32;
        fn GlobalFree(memory: *mut c_void) -> *mut c_void;
        fn GlobalSize(memory: *mut c_void) -> usize;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn listener_window_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    struct ClipboardGuard;

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    fn open_clipboard() -> Result<ClipboardGuard, String> {
        for attempt in 0..8 {
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Ok(ClipboardGuard);
            }
            thread::sleep(Duration::from_millis(10 + attempt * 5));
        }
        Err("clipboard is busy".to_string())
    }

    fn png_format_name() -> Vec<u16> {
        "PNG".encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(crate) fn sequence_number() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub(crate) fn post_close(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as Hwnd, WM_CLOSE, 0, 0);
            }
        }
    }

    pub(crate) fn spawn_listener(
        shared: Arc<AgentShared>,
        ready: Sender<Result<isize, String>>,
    ) -> io::Result<JoinHandle<()>> {
        thread::Builder::new()
            .name("palmforge-clipboard-listener".into())
            .spawn(move || listener_thread(shared, ready))
    }

    fn listener_thread(shared: Arc<AgentShared>, ready: Sender<Result<isize, String>>) {
        static CLASS_COUNTER: AtomicU64 = AtomicU64::new(1);
        let class_name = format!(
            "PalmForgeClipboardListener{}",
            CLASS_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let class_wide = wide(&class_name);
        let window_title = wide("PalmForge clipboard listener");
        let instance = unsafe { GetModuleHandleW(null_mut()) };
        let wnd_class = WndClassExW {
            cb_size: size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(listener_window_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: null_mut(),
            h_cursor: null_mut(),
            hbr_background: null_mut(),
            lpsz_menu_name: null_mut(),
            lpsz_class_name: class_wide.as_ptr(),
            h_icon_sm: null_mut(),
        };
        if unsafe { RegisterClassExW(&wnd_class) } == 0 {
            let _ = ready.send(Err(format!(
                "注册剪贴板监听窗口失败：{}",
                std::io::Error::last_os_error()
            )));
            return;
        }
        // HWND_MESSAGE is (HWND)-3; message-only windows receive clipboard
        // notifications without creating a visible top-level window.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_wide.as_ptr(),
                window_title.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                (-3isize) as Hwnd,
                null_mut(),
                instance,
                null_mut(),
            )
        };
        if hwnd.is_null() {
            let _ = ready.send(Err(format!(
                "创建剪贴板监听窗口失败：{}",
                std::io::Error::last_os_error()
            )));
            unsafe {
                UnregisterClassW(class_wide.as_ptr(), instance);
            }
            return;
        }
        if unsafe { AddClipboardFormatListener(hwnd) } == 0 {
            let _ = ready.send(Err(format!(
                "注册剪贴板事件监听失败：{}",
                std::io::Error::last_os_error()
            )));
            unsafe {
                DestroyWindow(hwnd);
                UnregisterClassW(class_wide.as_ptr(), instance);
            }
            return;
        }

        // Seed local history with whatever is already on the clipboard.  This
        // runs before the network thread starts, so the initial hello includes
        // the current pre-connection clipboard.
        handle_clipboard_event(&shared, true);
        let _ = ready.send(Ok(hwnd as isize));

        let mut message: Msg = unsafe { std::mem::zeroed() };
        loop {
            if shared.stop.load(Ordering::SeqCst) {
                break;
            }
            let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if result <= 0 {
                break;
            }
            if message.message == WM_CLIPBOARDUPDATE {
                handle_clipboard_event(&shared, false);
                continue;
            }
            if message.message == WM_CLOSE {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        unsafe {
            RemoveClipboardFormatListener(hwnd);
            DestroyWindow(hwnd);
            UnregisterClassW(class_wide.as_ptr(), instance);
        }
    }

    fn handle_clipboard_event(shared: &Arc<AgentShared>, seed: bool) {
        // The same lock is held while applying a programmatic clipboard write,
        // so the sequence number recorded there is guaranteed to be visible to
        // this handler before it reads the current clipboard.
        let _guard = shared
            .clipboard_write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let sequence = sequence_number();
        let suppressed = shared.suppressed_sequence.load(Ordering::SeqCst);
        if suppressed != 0 && sequence == suppressed {
            return;
        }
        let content = match read_clipboard() {
            Ok(content) => content,
            Err(error) => {
                eprintln!("[clipboard-agent] cannot read Windows clipboard: {error}");
                return;
            }
        };
        drop(_guard);
        handle_local_content(shared, content, seed);
    }

    fn read_clipboard() -> Result<ClipboardContent, String> {
        match read_text()? {
            ClipboardContent::Empty => read_image(),
            other => Ok(other),
        }
    }

    fn read_text() -> Result<ClipboardContent, String> {
        let _guard = open_clipboard()?;
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return Ok(ClipboardContent::Empty);
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return Ok(ClipboardContent::Empty);
            }
            let units = GlobalSize(handle) / 2;
            if units == 0 {
                return Ok(ClipboardContent::Empty);
            }
            let pointer = GlobalLock(handle) as *const u16;
            if pointer.is_null() {
                return Err("cannot lock clipboard text".to_string());
            }
            let mut length = 0usize;
            while length < units && *pointer.add(length) != 0 {
                length += 1;
            }
            let result = if length == 0 {
                ClipboardContent::Empty
            } else {
                let units = std::slice::from_raw_parts(pointer, length);
                ClipboardContent::Text(String::from_utf16_lossy(units))
            };
            GlobalUnlock(handle);
            Ok(result)
        }
    }

    fn read_image() -> Result<ClipboardContent, String> {
        let _guard = open_clipboard()?;
        unsafe {
            let png_format = RegisterClipboardFormatW(png_format_name().as_ptr());
            if png_format != 0 && IsClipboardFormatAvailable(png_format) != 0 {
                if let Some(blob) = clipboard_blob(png_format) {
                    if let Some(png) = trim_png(&blob) {
                        if let Some((width, height)) = png_dimensions(png) {
                            if dimensions_allowed(width, height)
                                && image::load_from_memory_with_format(
                                    png,
                                    image::ImageFormat::Png,
                                )
                                .is_ok()
                            {
                                return Ok(ClipboardContent::Image(png.to_vec()));
                            }
                        }
                    }
                }
            }
            if IsClipboardFormatAvailable(CF_DIB) != 0 {
                if let Some(dib) = clipboard_blob(CF_DIB) {
                    return image_from_dib(&dib);
                }
            }
            Ok(ClipboardContent::Empty)
        }
    }

    unsafe fn clipboard_blob(format: u32) -> Option<Vec<u8>> {
        unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return None;
            }
            let size = GlobalSize(handle);
            if size == 0 || size > MAX_CLIPBOARD_BLOB_BYTES {
                return None;
            }
            let pointer = GlobalLock(handle) as *const u8;
            if pointer.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(pointer, size).to_vec();
            GlobalUnlock(handle);
            Some(bytes)
        }
    }

    fn dimensions_allowed(width: u32, height: u32) -> bool {
        width > 0
            && height > 0
            && width <= MAX_IMAGE_DIMENSION
            && height <= MAX_IMAGE_DIMENSION
            && (width as u64).saturating_mul(height as u64) <= MAX_IMAGE_PIXELS
    }

    fn trim_png(bytes: &[u8]) -> Option<&[u8]> {
        const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
        if bytes.len() < 8 || !bytes.starts_with(&SIGNATURE) {
            return None;
        }
        let mut offset = 8usize;
        loop {
            if offset + 12 > bytes.len() {
                return None;
            }
            let length =
                u32::from_be_bytes(bytes[offset..offset + 4].try_into().ok()?) as usize;
            let chunk_type = &bytes[offset + 4..offset + 8];
            let end = offset.checked_add(12)?.checked_add(length)?;
            if end > bytes.len() {
                return None;
            }
            if chunk_type == b"IEND" {
                return Some(&bytes[..end]);
            }
            offset = end;
        }
    }

    fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
        if bytes.len() < 24 || !bytes.starts_with(&SIGNATURE) {
            return None;
        }
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        Some((width, height))
    }

    fn image_to_png(image: image::DynamicImage) -> Result<ClipboardContent, String> {
        if !dimensions_allowed(image.width(), image.height()) {
            return Ok(ClipboardContent::Empty);
        }
        let mut output = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut output), image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(ClipboardContent::Image(output))
    }

    fn image_from_dib(dib: &[u8]) -> Result<ClipboardContent, String> {
        if dib.len() < 40 {
            return Err("DIB too short".to_string());
        }
        let header_size = u32::from_le_bytes(dib[0..4].try_into().unwrap()) as usize;
        if header_size < 40 || header_size > dib.len() {
            return Err("unsupported DIB header".to_string());
        }
        let width = i32::from_le_bytes(dib[4..8].try_into().unwrap());
        let height = i32::from_le_bytes(dib[8..12].try_into().unwrap());
        if width <= 0 || height == 0 {
            return Err("invalid DIB dimensions".to_string());
        }
        let width_u = width as u32;
        let height_u = height.unsigned_abs();
        if !dimensions_allowed(width_u, height_u) {
            return Ok(ClipboardContent::Empty);
        }
        let bit_count = u16::from_le_bytes(dib[14..16].try_into().unwrap());
        if bit_count == 0 || bit_count > 32 {
            return Err("unsupported DIB bit depth".to_string());
        }
        let compression = u32::from_le_bytes(dib[16..20].try_into().unwrap());
        let colors_used = u32::from_le_bytes(dib[32..36].try_into().unwrap());
        let mut extra = 0usize;
        if bit_count <= 8 {
            let colors = if colors_used == 0 {
                1usize << bit_count
            } else {
                colors_used as usize
            };
            extra = extra.saturating_add(colors.saturating_mul(4));
        }
        if header_size == 40 && compression == 3 {
            extra = extra.saturating_add(12);
        }
        let offset_bits = 14usize
            .checked_add(header_size)
            .and_then(|value| value.checked_add(extra))
            .ok_or_else(|| "DIB size overflow".to_string())?;
        if offset_bits > 14 + dib.len() {
            return Err("DIB palette out of range".to_string());
        }
        let file_size = 14usize
            .checked_add(dib.len())
            .ok_or_else(|| "DIB size overflow".to_string())?;
        if file_size > u32::MAX as usize {
            return Err("DIB too large".to_string());
        }
        let mut bmp = Vec::with_capacity(file_size);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
        bmp.extend_from_slice(&[0u8; 4]);
        bmp.extend_from_slice(&(offset_bits as u32).to_le_bytes());
        bmp.extend_from_slice(dib);
        let image = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
            .map_err(|error| error.to_string())?;
        image_to_png(image)
    }

    unsafe fn set_clipboard_blob(format: u32, data: &[u8]) -> Result<(), String> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, data.len());
            if memory.is_null() {
                return Err("GlobalAlloc failed".to_string());
            }
            let destination = GlobalLock(memory);
            if destination.is_null() {
                GlobalFree(memory);
                return Err("GlobalLock failed".to_string());
            }
            copy_nonoverlapping(data.as_ptr(), destination as *mut u8, data.len());
            GlobalUnlock(memory);
            if SetClipboardData(format, memory).is_null() {
                GlobalFree(memory);
                return Err("SetClipboardData failed".to_string());
            }
            Ok(())
        }
    }

    pub(crate) fn write_text(text: &str) -> Result<(), String> {
        if text.contains('\0') {
            return Err("text contains NUL".to_string());
        }
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * size_of::<u16>();
        let _guard = open_clipboard()?;
        unsafe {
            if EmptyClipboard() == 0 {
                return Err("EmptyClipboard failed".to_string());
            }
            let memory = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes);
            if memory.is_null() {
                return Err("GlobalAlloc failed".to_string());
            }
            let destination = GlobalLock(memory);
            if destination.is_null() {
                GlobalFree(memory);
                return Err("GlobalLock failed".to_string());
            }
            copy_nonoverlapping(wide.as_ptr(), destination as *mut u16, wide.len());
            GlobalUnlock(memory);
            if SetClipboardData(CF_UNICODETEXT, memory).is_null() {
                GlobalFree(memory);
                return Err("SetClipboardData failed".to_string());
            }
            Ok(())
        }
    }

    pub(crate) fn write_image(png: &[u8]) -> Result<(), String> {
        let (width, height) = png_dimensions(png).ok_or_else(|| "not a PNG".to_string())?;
        if !dimensions_allowed(width, height) {
            return Err("image dimensions are too large".to_string());
        }
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        let rgba = image.to_rgba8();
        let width_usize = width as usize;
        let height_usize = height as usize;
        let row_bytes = (width_usize * 3 + 3) & !3;
        let pixel_bytes = row_bytes
            .checked_mul(height_usize)
            .ok_or_else(|| "image size overflow".to_string())?;
        let dib_size = 40usize
            .checked_add(pixel_bytes)
            .ok_or_else(|| "image size overflow".to_string())?;
        if dib_size > u32::MAX as usize {
            return Err("image is too large".to_string());
        }
        let mut dib = vec![0u8; dib_size];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
        dib[8..12].copy_from_slice(&(height as i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[16..20].copy_from_slice(&0u32.to_le_bytes());
        dib[20..24].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
        for y in 0..height_usize {
            let source_y = height_usize - 1 - y;
            let row_start = 40 + y * row_bytes;
            for x in 0..width_usize {
                let [red, green, blue, _] = rgba.get_pixel(x as u32, source_y as u32).0;
                let index = row_start + x * 3;
                dib[index] = blue;
                dib[index + 1] = green;
                dib[index + 2] = red;
            }
        }

        let _guard = open_clipboard()?;
        unsafe {
            if EmptyClipboard() == 0 {
                return Err("EmptyClipboard failed".to_string());
            }
            set_clipboard_blob(CF_DIB, &dib)?;
            let png_format = RegisterClipboardFormatW(png_format_name().as_ptr());
            if png_format != 0 {
                // Keep the original PNG bytes too for lossless alpha and exact
                // image round trips.  CF_DIB alone works for most applications.
                let _ = set_clipboard_blob(png_format, png);
            }
            Ok(())
        }
    }

}

#[cfg(windows)]
pub(crate) use platform::{
    post_close, sequence_number, spawn_listener, write_image, write_text,
};

#[cfg(not(windows))]
mod platform {
    use super::{AgentShared, ClipboardContent};
    use std::io;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};

    pub(crate) fn sequence_number() -> u32 {
        0
    }

    pub(crate) fn post_close(_hwnd: isize) {}

    pub(crate) fn write_text(_text: &str) -> Result<(), String> {
        Err("clipboard sync is only available on Windows".into())
    }

    pub(crate) fn write_image(_png: &[u8]) -> Result<(), String> {
        Err("clipboard sync is only available on Windows".into())
    }

    pub(crate) fn spawn_listener(
        _shared: Arc<AgentShared>,
        ready: Sender<Result<isize, String>>,
    ) -> io::Result<JoinHandle<()>> {
        thread::Builder::new().spawn(move || {
            let _ = ready.send(Err(
                "the clipboard listener is only available on Windows".into()
            ));
        })
    }
}

#[cfg(not(windows))]
pub(crate) use platform::{
    post_close, sequence_number, spawn_listener, write_image, write_text,
};
