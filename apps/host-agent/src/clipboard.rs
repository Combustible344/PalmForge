//! Clipboard channel for the PalmForge input-method client.
//!
//! The input phone app owns TCP 47800. Clipboard sync runs on its own TCP port
//! (default 47802) so the phone's default input method can stay connected while
//! the existing PalmForge app keeps the normal input session open.
//!
//! Text is sent as one hex line. Images are sent as chunked PNG:
//!   IMG_BEGIN <byteLength>
//!   IMG_CHUNK <base64>      (48 KiB raw per chunk)
//!   IMG_END

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub const MAX_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const IMAGE_CHUNK_BYTES: usize = 48 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub enum ClipboardRead {
    Text(String),
    Image(Vec<u8>),
    Empty,
    TooLarge,
}

/// Starts the clipboard TCP service. Port 0 disables the service.
pub fn start_server(port: u16) {
    if port == 0 {
        println!("Clipboard: disabled");
        return;
    }
    let listener = match TcpListener::bind(("0.0.0.0", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!(
                "warning: cannot listen for clipboard sync on TCP port {port} ({error}); \
                 input and microphone remain available."
            );
            return;
        }
    };
    println!(
        "Clipboard: TCP {port} (text + image sync for the companion input method)"
    );
    thread::spawn(move || loop {
        match listener.accept() {
            Ok((stream, peer)) => {
                println!("[clipboard] client connected from {peer}");
                if let Err(error) = handle_client(stream) {
                    eprintln!("[clipboard] session error: {error}");
                }
                println!("[clipboard] client disconnected; ready for another IME client");
            }
            Err(error) => {
                eprintln!("[clipboard] accept error: {error}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    });
}

fn handle_client(stream: TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;

    let mut writer = stream.try_clone()?;
    let reader_stream = stream.try_clone()?;
    reader_stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let mut reader = BufReader::new(reader_stream);

    let mut hello = String::new();
    if reader.read_line(&mut hello)? == 0 {
        return Ok(());
    }
    let hello = hello.trim_end_matches(|character| character == '\r' || character == '\n');
    let mut parts = hello.split_whitespace();
    let command = parts.next().unwrap_or("");
    let name = parts.next().unwrap_or("ime");
    if command != "HELLO_CLIP" {
        let _ = writer.write_all(b"NO\n");
        let _ = writer.flush();
        return Ok(());
    }

    writer.write_all(b"OK\n")?;
    writer.flush()?;
    reader.get_ref().set_read_timeout(None)?;
    stream.set_read_timeout(None)?;
    println!("[clipboard] paired with {name}");

    loop {
        let mut line = String::new();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            break;
        }
        let line = line.trim_end_matches(|character| character == '\r' || character == '\n');
        if line.is_empty() {
            continue;
        }
        if line == "GET" {
            write_get_response(&mut writer)?;
            continue;
        }
        if let Some(remaining) = line.strip_prefix("IMG_BEGIN ") {
            receive_image(&mut reader, &mut writer, remaining)?;
            continue;
        }
        let reply = handle_command(line);
        write_line(&mut writer, &reply)?;
    }
    Ok(())
}

fn write_line(writer: &mut TcpStream, line: &str) -> io::Result<()> {
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn write_get_response(writer: &mut TcpStream) -> io::Result<()> {
    match read_clipboard() {
        Ok(ClipboardRead::Text(text)) if text.len() <= MAX_TEXT_BYTES => write_line(
            writer,
            &format!("CLIP {}", encode_hex(text.as_bytes())),
        ),
        Ok(ClipboardRead::Text(_)) | Ok(ClipboardRead::TooLarge) => {
            write_line(writer, "ERR CLIP_TOO_LARGE")
        }
        Ok(ClipboardRead::Image(png)) if png.len() <= MAX_IMAGE_BYTES => {
            write_line(writer, &format!("IMG_BEGIN {}", png.len()))?;
            for chunk in png.chunks(IMAGE_CHUNK_BYTES) {
                writer.write_all(b"IMG_CHUNK ")?;
                writer.write_all(STANDARD.encode(chunk).as_bytes())?;
                writer.write_all(b"\n")?;
            }
            writer.write_all(b"IMG_END\n")?;
            writer.flush()
        }
        Ok(ClipboardRead::Image(_)) => write_line(writer, "ERR CLIP_TOO_LARGE"),
        Ok(ClipboardRead::Empty) => write_line(writer, "CLIP EMPTY"),
        Err(_) => write_line(writer, "ERR CLIPBOARD"),
    }
}

fn receive_image(
    reader: &mut BufReader<TcpStream>,
    writer: &mut TcpStream,
    declared: &str,
) -> io::Result<()> {
    let expected = match declared.trim().parse::<usize>() {
        Ok(value) if value > 0 && value <= MAX_IMAGE_BYTES => value,
        _ => {
            write_line(writer, "ERR CLIP_TOO_LARGE")?;
            return Ok(());
        }
    };
    write_line(writer, "IMG_READY")?;
    let mut data = Vec::with_capacity(expected);
    let mut failed = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let line = line.trim_end_matches(|character| character == '\r' || character == '\n');
        if line == "IMG_END" {
            break;
        }
        if let Some(payload) = line.strip_prefix("IMG_CHUNK ") {
            match STANDARD.decode(payload) {
                Ok(chunk) => {
                    if data.len().saturating_add(chunk.len()) > expected
                        || data.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES
                    {
                        failed = true;
                    } else {
                        data.extend_from_slice(&chunk);
                    }
                }
                Err(_) => failed = true,
            }
        } else {
            failed = true;
        }
    }
    if failed || data.len() != expected {
        write_line(writer, "ERR BAD_IMAGE")?;
        return Ok(());
    }
    match write_image(&data) {
        Ok(()) => write_line(writer, "OK")?,
        Err(_) => write_line(writer, "ERR CLIPBOARD")?,
    }
    Ok(())
}

/// Pure protocol core, kept separate so it can be unit-tested without touching
/// the real Windows clipboard.
fn handle_command(line: &str) -> String {
    if line == "PING" {
        return "PONG".to_string();
    }
    if let Some(hex) = line.strip_prefix("SET ") {
        if hex.len() > MAX_TEXT_BYTES * 2 {
            return "ERR CLIP_TOO_LARGE".to_string();
        }
        let bytes = match crate::decode_hex(hex) {
            Ok(bytes) => bytes,
            Err(_) => return "ERR BAD_HEX".to_string(),
        };
        if bytes.len() > MAX_TEXT_BYTES {
            return "ERR CLIP_TOO_LARGE".to_string();
        }
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => return "ERR BAD_TEXT".to_string(),
        };
        if text.contains('\0') {
            return "ERR BAD_TEXT".to_string();
        }
        return match write_text(&text) {
            Ok(()) => "OK".to_string(),
            Err(_) => "ERR CLIPBOARD".to_string(),
        };
    }
    "ERR UNKNOWN".to_string()
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(windows)]
mod platform {
    use super::*;
    use image::{DynamicImage, ImageFormat};
    use std::ffi::c_void;
    use std::io::Cursor;
    use std::ptr::{copy_nonoverlapping, null_mut};

    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;
    const MAX_IMAGE_DIMENSION: u32 = 16_384;
    const MAX_IMAGE_PIXELS: u64 = 40_000_000;
    const MAX_CLIPBOARD_BLOB_BYTES: usize = 256 * 1024 * 1024;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, memory: *mut c_void) -> *mut c_void;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(memory: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(memory: *mut c_void) -> i32;
        fn GlobalFree(memory: *mut c_void) -> *mut c_void;
        fn GlobalSize(memory: *mut c_void) -> usize;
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
            let opened = unsafe { OpenClipboard(null_mut()) };
            if opened != 0 {
                return Ok(ClipboardGuard);
            }
            thread::sleep(Duration::from_millis(10 + attempt * 5));
        }
        Err("clipboard is busy".to_string())
    }

    fn png_format_name() -> Vec<u16> {
        "PNG".encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_clipboard() -> Result<ClipboardRead, String> {
        match read_text()? {
            ClipboardRead::Empty => read_image(),
            other => Ok(other),
        }
    }

    pub fn read_text() -> Result<ClipboardRead, String> {
        let _guard = open_clipboard()?;
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return Ok(ClipboardRead::Empty);
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return Ok(ClipboardRead::Empty);
            }
            let units = GlobalSize(handle) / 2;
            if units == 0 {
                return Ok(ClipboardRead::Empty);
            }
            let pointer = GlobalLock(handle) as *const u16;
            if pointer.is_null() {
                return Err("cannot lock clipboard text".to_string());
            }
            let scan_limit = units.min(MAX_TEXT_BYTES + 1);
            let mut length = 0usize;
            while length < scan_limit && *pointer.add(length) != 0 {
                length += 1;
            }
            let result = if length >= MAX_TEXT_BYTES + 1 {
                ClipboardRead::TooLarge
            } else if length == 0 {
                ClipboardRead::Empty
            } else {
                let units = std::slice::from_raw_parts(pointer, length);
                let text = String::from_utf16_lossy(units);
                if text.len() > MAX_TEXT_BYTES {
                    ClipboardRead::TooLarge
                } else {
                    ClipboardRead::Text(text)
                }
            };
            GlobalUnlock(handle);
            Ok(result)
        }
    }

    pub fn read_image() -> Result<ClipboardRead, String> {
        let _guard = open_clipboard()?;
        unsafe {
            let png_format = RegisterClipboardFormatW(png_format_name().as_ptr());
            if png_format != 0 && IsClipboardFormatAvailable(png_format) != 0 {
                if let Some(blob) = clipboard_blob(png_format) {
                    if let Some(png) = trim_png(&blob) {
                        if let Some((width, height)) = png_dimensions(png) {
                            if dimensions_allowed(width, height)
                                && png.len() <= MAX_IMAGE_BYTES
                                && image::load_from_memory_with_format(png, ImageFormat::Png)
                                    .is_ok()
                            {
                                return Ok(ClipboardRead::Image(png.to_vec()));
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
            Ok(ClipboardRead::Empty)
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

    fn image_to_png(image: DynamicImage) -> Result<ClipboardRead, String> {
        if !dimensions_allowed(image.width(), image.height()) {
            return Ok(ClipboardRead::TooLarge);
        }
        let mut output = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut output), ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        if output.len() > MAX_IMAGE_BYTES {
            Ok(ClipboardRead::TooLarge)
        } else {
            Ok(ClipboardRead::Image(output))
        }
    }

    fn image_from_dib(dib: &[u8]) -> Result<ClipboardRead, String> {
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
            return Ok(ClipboardRead::TooLarge);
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
        let image = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)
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

    pub fn write_text(text: &str) -> Result<(), String> {
        if text.len() > MAX_TEXT_BYTES {
            return Err("text is too large".to_string());
        }
        if text.contains('\0') {
            return Err("text contains NUL".to_string());
        }
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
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

    pub fn write_image(png: &[u8]) -> Result<(), String> {
        let (width, height) = png_dimensions(png).ok_or_else(|| "not a PNG".to_string())?;
        if !dimensions_allowed(width, height) {
            return Err("image dimensions are too large".to_string());
        }
        let image = image::load_from_memory_with_format(png, ImageFormat::Png)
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
                let [red, green, blue, _] =
                    rgba.get_pixel(x as u32, source_y as u32).0;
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
                // Keep the original PNG bytes too, for lossless alpha and exact
                // phone-origin round trips. DIB alone is enough for most apps.
                let _ = set_clipboard_blob(png_format, png);
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn read_clipboard() -> Result<ClipboardRead, String> {
        Ok(ClipboardRead::Empty)
    }

    pub fn read_image() -> Result<ClipboardRead, String> {
        Ok(ClipboardRead::Empty)
    }

    pub fn write_text(_text: &str) -> Result<(), String> {
        Err("clipboard sync is only available on Windows".to_string())
    }

    pub fn write_image(_png: &[u8]) -> Result<(), String> {
        Err("clipboard image sync is only available on Windows".to_string())
    }
}

use platform::{read_clipboard, write_image, write_text};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_handles_unicode() {
        let text = "你好 PalmForge\nline 2";
        let hex = encode_hex(text.as_bytes());
        let bytes = crate::decode_hex(&hex).expect("valid hex");
        assert_eq!(String::from_utf8(bytes).unwrap(), text);
    }

    #[test]
    fn malformed_clipboard_commands_are_rejected() {
        assert_eq!(handle_command("XYZ"), "ERR UNKNOWN");
        assert_eq!(handle_command("SET 0"), "ERR BAD_HEX");
        assert_eq!(handle_command("SET 00"), "ERR BAD_TEXT");
        let oversized = "SET ".to_string() + &"61".repeat(MAX_TEXT_BYTES + 1);
        assert_eq!(handle_command(&oversized), "ERR CLIP_TOO_LARGE");
    }
}
