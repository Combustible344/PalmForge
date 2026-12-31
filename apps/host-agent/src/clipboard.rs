//! Plain-text clipboard channel for the PalmForge input-method client.
//!
//! The input phone app owns TCP 47800. Clipboard sync runs on its own TCP port
//! (default 47802) so the phone's default input method can stay connected while
//! the existing PalmForge app keeps the normal input session open.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub const MAX_TEXT_BYTES: usize = 64 * 1024;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub enum ClipboardRead {
    Text(String),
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
    println!("Clipboard: TCP {port} (plain-text sync for the companion input method)");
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
        let reply = handle_command(line);
        writer.write_all(reply.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}

/// Pure protocol core, kept separate so it can be unit-tested without touching
/// the real Windows clipboard.
fn handle_command(line: &str) -> String {
    if line == "PING" {
        return "PONG".to_string();
    }
    if line == "GET" {
        return match read_text() {
            Ok(ClipboardRead::Text(text)) if text.len() <= MAX_TEXT_BYTES => {
                format!("CLIP {}", encode_hex(text.as_bytes()))
            }
            Ok(ClipboardRead::Text(_)) | Ok(ClipboardRead::TooLarge) => {
                "ERR CLIP_TOO_LARGE".to_string()
            }
            Ok(ClipboardRead::Empty) => "CLIP EMPTY".to_string(),
            Err(_) => "ERR CLIPBOARD".to_string(),
        };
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
    use std::ffi::c_void;
    use std::ptr::{copy_nonoverlapping, null_mut};

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, memory: *mut c_void) -> *mut c_void;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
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
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn read_text() -> Result<ClipboardRead, String> {
        Ok(ClipboardRead::Empty)
    }

    pub fn write_text(_text: &str) -> Result<(), String> {
        Err("clipboard sync is only available on Windows".to_string())
    }
}

use platform::{read_text, write_text};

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
