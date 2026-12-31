#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod clipboard;
mod gui;

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::process;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_PORT: u16 = 47800;
const DEFAULT_DISCOVERY_PORT: u16 = 47801;
const DEFAULT_CLIPBOARD_PORT: u16 = 47802;
const DEFAULT_SENSITIVITY: f32 = 1.4;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const DISCOVERY_REQUEST: &[u8] = b"PALMFORGE_DISCOVER_V1";
const DISCOVERY_REQUEST_V2: &[u8] = b"PALMFORGE_DISCOVER_V2";

pub struct UiState {
    pub ip: String,
    pub port: u16,
    pub mode: String,
    pub connected_phone: Option<String>,
    pub mic_active: bool,
}

pub type SharedUiState = Arc<Mutex<UiState>>;

#[derive(Clone)]
struct Config {
    port: u16,
    discovery_port: u16,
    clipboard_port: u16,
    sensitivity: f32,
    dry_run: bool,
    mic_device: Option<String>,
    headless: bool,
}

impl Config {
    fn parse() -> Result<Self, String> {
        let mut port = DEFAULT_PORT;
        let mut discovery_port = DEFAULT_DISCOVERY_PORT;
        let mut clipboard_port = DEFAULT_CLIPBOARD_PORT;
        let mut sensitivity = DEFAULT_SENSITIVITY;
        let mut dry_run = false;
        let mut mic_device = None;
        let mut headless = false;
        let mut args = std::env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--port" => {
                    port = args
                        .next()
                        .ok_or("--port requires a value")?
                        .parse()
                        .map_err(|_| "--port must be a number")?;
                }
                "--sensitivity" => {
                    sensitivity = args
                        .next()
                        .ok_or("--sensitivity requires a value")?
                        .parse()
                        .map_err(|_| "--sensitivity must be a number")?;
                }
                "--discovery-port" => {
                    discovery_port = args
                        .next()
                        .ok_or("--discovery-port requires a value")?
                        .parse()
                        .map_err(|_| "--discovery-port must be a number (0 disables it)")?;
                }
                "--clipboard-port" => {
                    clipboard_port = args
                        .next()
                        .ok_or("--clipboard-port requires a value")?
                        .parse()
                        .map_err(|_| "--clipboard-port must be a number (0 disables it)")?;
                }
                "--dry-run" => dry_run = true,
                "--headless" => headless = true,
                "--mic-device" => {
                    mic_device = Some(args.next().ok_or("--mic-device requires a value")?)
                }
                "--help" | "-h" => {
                    print_help();
                    process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        if !(0.1..=10.0).contains(&sensitivity) {
            return Err("sensitivity must be between 0.1 and 10.0".into());
        }

        Ok(Self {
            port,
            discovery_port,
            clipboard_port,
            sensitivity,
            dry_run,
            mic_device,
            headless,
        })
    }
}

fn print_help() {
    println!(
        "\
PalmForge host MVP (Windows only)

USAGE:
    palmforge-host.exe [OPTIONS]

OPTIONS:
    --port <PORT>             TCP listen port (default: {DEFAULT_PORT})
    --discovery-port <PORT>   UDP LAN auto-discovery port (default: {DEFAULT_DISCOVERY_PORT};
                              0 disables discovery)
    --clipboard-port <PORT>   TCP clipboard-sync port for the companion input method
                              (default: {DEFAULT_CLIPBOARD_PORT}; 0 disables clipboard sync)
    --sensitivity <FACTOR>    Mouse movement multiplier (default: {DEFAULT_SENSITIVITY})
    --mic-device <NAME>       Phone-mic playback device substring (default: CABLE Input if found,
                              otherwise Windows default output)
    --dry-run                 Do not call SendInput; print received commands
    --headless                Run the server in the console without the control window
    -h, --help                Print this help

The phone can auto-detect this host on the same LAN, or enter the printed IP and port
manually. No pairing code. This is a local prototype: plaintext TCP, no authentication.
Clipboard sync supports UTF-8 text up to 64 KiB and PNG images up to 12 MiB; it
requires the companion Fcitx5 input method."
    );
}

fn local_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()? {
        std::net::SocketAddr::V4(addr) => Some(*addr.ip()),
        std::net::SocketAddr::V6(_) => None,
    }
}

fn local_host_name() -> String {
    let raw = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "PalmForge PC".to_string());
    let cleaned: String = raw
        .chars()
        .map(|character| if character.is_control() { ' ' } else { character })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "PalmForge PC".to_string()
    } else {
        cleaned.chars().take(64).collect()
    }
}

fn discovery_reply(tcp_port: u16) -> String {
    format!("PALMFORGE_HOST_V1 {tcp_port} {}", local_host_name())
}

fn discovery_reply_v2(tcp_port: u16, clipboard_port: u16) -> String {
    format!(
        "PALMFORGE_HOST_V2 {tcp_port} {clipboard_port} {}",
        local_host_name()
    )
}

fn start_discovery(port: u16, tcp_port: u16, clipboard_port: u16) {
    if port == 0 {
        println!("Discovery: disabled");
        return;
    }
    let socket = match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(socket) => socket,
        Err(err) => {
            eprintln!(
                "warning: cannot listen for UDP LAN discovery on port {port} ({err}); \
                 the phone can still connect with a manually entered address."
            );
            return;
        }
    };
    let reply = discovery_reply(tcp_port);
    let reply_v2 = discovery_reply_v2(tcp_port, clipboard_port);
    println!("Discovery: UDP {port} (LAN auto-detect enabled)");
    std::thread::spawn(move || {
        let mut buffer = [0u8; 256];
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((length, peer)) => {
                    if &buffer[..length] == DISCOVERY_REQUEST {
                        let _ = socket.send_to(reply.as_bytes(), peer);
                    } else if &buffer[..length] == DISCOVERY_REQUEST_V2 {
                        let _ = socket.send_to(reply_v2.as_bytes(), peer);
                    }
                }
                Err(err) => {
                    eprintln!("discovery receive error: {err}");
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    });
}

fn main() {
    win::init_console();

    let config = match Config::parse() {
        Ok(config) => config,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("Run with --help for usage.");
            process::exit(2);
        }
    };

    let ip = local_ipv4().map(|ip| ip.to_string()).unwrap_or_else(|| {
        eprintln!("warning: could not determine the LAN IPv4 address; run `ipconfig` to find it.");
        "127.0.0.1".to_string()
    });

    let listener = match TcpListener::bind(("0.0.0.0", config.port)) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("error: cannot listen on TCP port {}: {err}", config.port);
            process::exit(1);
        }
    };

    println!("PalmForge Host MVP");
    println!("Local IP : {ip}");
    println!("Port     : {}", config.port);
    println!("Auth     : none (LAN prototype, no password)");
    println!(
        "Mode     : {}",
        if config.dry_run {
            "dry-run (no SendInput calls)"
        } else {
            "live (Windows SendInput)"
        }
    );
    println!("Waiting for phone...");
    println!(
        "If the phone cannot connect, allow TCP port {} for this program on Private networks.",
        config.port
    );
    if config.discovery_port != 0 {
        println!(
            "For LAN auto-detect, allow UDP port {} for this program on Private networks.",
            config.discovery_port
        );
    }
    if config.clipboard_port != 0 {
        println!(
            "For clipboard sync, allow TCP port {} for this program on Private networks.",
            config.clipboard_port
        );
    }
    println!();
    start_discovery(config.discovery_port, config.port, config.clipboard_port);
    clipboard::start_server(config.clipboard_port);

    let ui_state: SharedUiState = Arc::new(Mutex::new(UiState {
        ip: ip.clone(),
        port: config.port,
        mode: if config.dry_run {
            "dry-run 预览".to_string()
        } else {
            "真实注入".to_string()
        },
        connected_phone: None,
        mic_active: false,
    }));

    if config.headless {
        run_server(listener, &config, &ui_state);
    }

    let server_config = config.clone();
    let server_ui = Arc::clone(&ui_state);
    std::thread::spawn(move || run_server(listener, &server_config, &server_ui));

    if let Err(message) = gui::run(ui_state) {
        eprintln!("GUI error: {message}");
        gui::show_error(&format!("无法打开 PalmForge 控制窗口：\n{message}"));
    }
    process::exit(0);
}

fn set_phone(ui_state: &SharedUiState, phone: Option<String>) {
    let mut state = ui_state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.connected_phone = phone;
}

fn set_mic_active(ui_state: &SharedUiState, active: bool) {
    let mut state = ui_state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.mic_active = active;
}

fn run_server(listener: TcpListener, config: &Config, ui_state: &SharedUiState) -> ! {
    loop {
        match listener.accept() {
            Ok((stream, addr)) => {
                println!("Phone connected from {addr}");
                set_phone(ui_state, None);
                set_mic_active(ui_state, false);
                if let Err(err) = handle_client(stream, config, ui_state) {
                    eprintln!("session error: {err}");
                }
                set_phone(ui_state, None);
                set_mic_active(ui_state, false);
                println!("Phone disconnected. Ready for another phone...");
            }
            Err(err) => {
                eprintln!("accept error: {err}");
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn handle_client(
    stream: TcpStream,
    config: &Config,
    ui_state: &SharedUiState,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;

    let mut writer = stream.try_clone()?;
    let reader_stream = stream.try_clone()?;
    reader_stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let mut reader = BufReader::new(reader_stream);

    let mut hello = String::new();
    match reader.read_line(&mut hello) {
        Ok(0) => return Ok(()),
        Ok(_) => {}
        Err(err) => {
            let _ = writer.write_all(b"NO\n");
            return Err(err);
        }
    }
    let hello = hello.trim_end_matches(|c| c == '\r' || c == '\n');

    let mut parts = hello.split_whitespace();
    let command = parts.next().unwrap_or("");
    let name = parts.next().unwrap_or("phone");

    if command != "HELLO" {
        let _ = writer.write_all(b"NO\n");
        let _ = writer.flush();
        println!("Rejected handshake from peer (expected HELLO)");
        return Ok(());
    }

    writer.write_all(b"OK\n")?;
    writer.flush()?;
    reader.get_ref().set_read_timeout(None)?;
    stream.set_read_timeout(None)?;
    println!("Paired with {name}");
    set_phone(ui_state, Some(name.to_string()));

    let mut state = HostState::default();
    let mut motion = MotionAccumulator::default();
    let mut audio = audio::AudioSession::new(config.dry_run, config.mic_device.clone());
    let mut count: u64 = 0;

    let result = (|| -> io::Result<()> {
        loop {
            let mut line = String::new();
            let bytes_read = reader.read_line(&mut line)?;
            if bytes_read == 0 {
                break;
            }
            let line = line.trim_end_matches(|c| c == '\r' || c == '\n');
            if line.is_empty() {
                continue;
            }

            count += 1;
            if line == "PING" {
                let _ = writer.write_all(b"PONG\n");
                let _ = writer.flush();
                continue;
            }

            if line == "MIC 1" {
                set_mic_active(ui_state, true);
                audio.start();
                continue;
            }
            if line == "MIC 0" {
                set_mic_active(ui_state, false);
                audio.stop();
                continue;
            }
            if let Some(hex) = line.strip_prefix("A ") {
                match decode_hex(hex) {
                    Ok(pcm) if pcm.len() == audio::FRAME_BYTES => audio.feed(pcm),
                    Ok(_) => {}
                    Err(err) => eprintln!("ignored audio frame: {err}"),
                }
                continue;
            }

            if config.dry_run {
                if line.starts_with("M ") {
                    if count % 25 == 0 {
                        println!("[dry-run] {}", preview(&line));
                    }
                } else {
                    println!("[dry-run] {}", preview(&line));
                }
            }

            if let Err(err) = apply_command(
                &line,
                &mut state,
                &mut motion,
                config.sensitivity,
                config.dry_run,
            ) {
                eprintln!("ignored command #{}: {err}", count);
            }
        }
        Ok(())
    })();

    audio.stop();
    set_mic_active(ui_state, false);
    state.release_all(config.dry_run);
    println!("Released any held mouse buttons/keys; handled {count} messages.");
    result
}

fn preview(line: &str) -> String {
    const MAX: usize = 140;
    if line.len() <= MAX {
        line.to_string()
    } else {
        let mut end = MAX;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}... ({} chars)", &line[..end], line.len())
    }
}

#[derive(Default)]
struct HostState {
    left: bool,
    right: bool,
    middle: bool,
    keys: HashSet<u16>,
}

impl HostState {
    fn button_flag(&self, button: char) -> bool {
        match button {
            'L' => self.left,
            'R' => self.right,
            'M' => self.middle,
            _ => false,
        }
    }

    fn set_button(&mut self, button: char, down: bool, dry_run: bool) {
        let was_down = self.button_flag(button);
        match button {
            'L' => self.left = down,
            'R' => self.right = down,
            'M' => self.middle = down,
            _ => return,
        }
        if was_down != down && !dry_run {
            win::mouse_button(button, down);
        }
    }

    fn set_key(&mut self, vk: u16, down: bool, dry_run: bool) {
        let changed = if down {
            self.keys.insert(vk)
        } else {
            self.keys.remove(&vk)
        };
        if changed && !dry_run {
            win::key(vk, down);
        }
    }

    fn release_all(&mut self, dry_run: bool) {
        for button in ['L', 'R', 'M'] {
            if self.button_flag(button) {
                self.set_button(button, false, dry_run);
            }
        }
        let held_keys: Vec<u16> = self.keys.iter().copied().collect();
        for vk in held_keys {
            self.set_key(vk, false, dry_run);
        }
    }
}

#[derive(Default)]
struct MotionAccumulator {
    x: f32,
    y: f32,
}

impl MotionAccumulator {
    fn move_by(&mut self, dx: f32, dy: f32, dry_run: bool) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        self.x += dx;
        self.y += dy;
        let ix = self.x.trunc() as i32;
        let iy = self.y.trunc() as i32;
        self.x -= ix as f32;
        self.y -= iy as f32;
        if (ix != 0 || iy != 0) && !dry_run {
            win::mouse_move(ix, iy);
        }
    }
}

fn apply_command(
    line: &str,
    state: &mut HostState,
    motion: &mut MotionAccumulator,
    sensitivity: f32,
    dry_run: bool,
) -> Result<(), String> {
    let mut parts = line.split_whitespace();
    let command = parts.next().ok_or("empty command")?;

    match command {
        "M" => {
            let dx: f32 = parts
                .next()
                .ok_or("M requires dx")?
                .parse()
                .map_err(|_| "bad dx")?;
            let dy: f32 = parts
                .next()
                .ok_or("M requires dy")?
                .parse()
                .map_err(|_| "bad dy")?;
            motion.move_by(dx * sensitivity, dy * sensitivity, dry_run);
        }
        "C" => {
            let button = parts
                .next()
                .and_then(|s| s.chars().next())
                .ok_or("C requires L/R/M")?;
            if !matches!(button, 'L' | 'R' | 'M') {
                return Err("button must be L, R or M".into());
            }
            let down = parse_down(parts.next().ok_or("C requires down/up")?)?;
            state.set_button(button, down, dry_run);
        }
        "W" => {
            let ticks: i32 = parts
                .next()
                .ok_or("W requires ticks")?
                .parse()
                .map_err(|_| "bad wheel ticks")?;
            let ticks = ticks.clamp(-50, 50);
            if ticks != 0 && !dry_run {
                win::wheel(ticks);
            }
        }
        "K" => {
            let vk_raw = parts.next().ok_or("K requires hexadecimal VK")?;
            let vk = u16::from_str_radix(vk_raw, 16).map_err(|_| "bad virtual key")?;
            if vk == 0 || vk > 0xFE {
                return Err("virtual key out of range".into());
            }
            let down = parse_down(parts.next().ok_or("K requires down/up")?)?;
            state.set_key(vk, down, dry_run);
        }
        "T" => {
            let hex = parts.next().ok_or("T requires hex text")?;
            let bytes = decode_hex(hex)?;
            let text = String::from_utf8(bytes).map_err(|_| "T payload is not UTF-8")?;
            if !text.is_empty() && !dry_run {
                win::text(&text);
            }
        }
        other => return Err(format!("unknown command: {other}")),
    }

    Ok(())
}

fn parse_down(value: &str) -> Result<bool, String> {
    match value {
        "down" => Ok(true),
        "up" => Ok(false),
        _ => Err("state must be down or up".into()),
    }
}

pub(crate) fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    if !input.is_ascii() || input.len() % 2 != 0 {
        return Err("invalid hex text".into());
    }
    let mut output = Vec::with_capacity(input.len() / 2);
    let bytes = input.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        output.push((hi << 4) | lo);
    }
    Ok(output)
}

fn hex_nibble(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("invalid hex character".into()),
    }
}

#[cfg(windows)]
mod win {
    use std::mem::size_of;

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;

    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;

    const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeyboardInput {
        vk: u16,
        scan: u16,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union InputUnion {
        mi: MouseInput,
        ki: KeyboardInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Input {
        kind: u32,
        data: InputUnion,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SendInput(input_count: u32, inputs: *const Input, input_size: i32) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleOutputCP(code_page: u32) -> i32;
    }

    pub fn init_console() {
        unsafe {
            SetConsoleOutputCP(65001);
        }
    }

    fn send(inputs: &[Input]) {
        if inputs.is_empty() {
            return;
        }
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<Input>() as i32,
            );
        }
    }

    fn mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: u32) -> Input {
        Input {
            kind: INPUT_MOUSE,
            data: InputUnion {
                mi: MouseInput {
                    dx,
                    dy,
                    mouse_data,
                    flags,
                    time: 0,
                    extra_info: 0,
                },
            },
        }
    }

    fn key_input(vk: u16, scan: u16, flags: u32) -> Input {
        Input {
            kind: INPUT_KEYBOARD,
            data: InputUnion {
                ki: KeyboardInput {
                    vk,
                    scan,
                    flags,
                    time: 0,
                    extra_info: 0,
                },
            },
        }
    }

    pub fn mouse_move(dx: i32, dy: i32) {
        send(&[mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE)]);
    }

    pub fn mouse_button(button: char, down: bool) {
        let flag = match (button, down) {
            ('L', true) => MOUSEEVENTF_LEFTDOWN,
            ('L', false) => MOUSEEVENTF_LEFTUP,
            ('R', true) => MOUSEEVENTF_RIGHTDOWN,
            ('R', false) => MOUSEEVENTF_RIGHTUP,
            ('M', true) => MOUSEEVENTF_MIDDLEDOWN,
            ('M', false) => MOUSEEVENTF_MIDDLEUP,
            _ => return,
        };
        send(&[mouse_input(0, 0, 0, flag)]);
    }

    pub fn wheel(ticks: i32) {
        let data = ticks.saturating_mul(120) as u32;
        send(&[mouse_input(0, 0, data, MOUSEEVENTF_WHEEL)]);
    }

    fn is_extended_key(vk: u16) -> bool {
        matches!(
            vk,
            0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x90
        )
    }

    pub fn key(vk: u16, down: bool) {
        let mut flags = 0;
        if is_extended_key(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        send(&[key_input(vk, 0, flags)]);
    }

    pub fn text(text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        for chunk in units.chunks(256) {
            let mut inputs = Vec::with_capacity(chunk.len() * 2);
            for &unit in chunk {
                inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
                inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
            send(&inputs);
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn init_console() {}
    pub fn mouse_move(_dx: i32, _dy: i32) {}
    pub fn mouse_button(_button: char, _down: bool) {}
    pub fn wheel(_ticks: i32) {}
    pub fn key(_vk: u16, _down: bool) {}
    pub fn text(_text: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_reply_matches_android_wire_format() {
        let reply = discovery_reply(47800);
        let parts: Vec<&str> = reply.splitn(3, ' ').collect();
        assert_eq!(parts.len(), 3, "reply must be PREFIX PORT HOST");
        assert_eq!(parts[0], "PALMFORGE_HOST_V1");
        assert_eq!(parts[1], "47800");
        assert!(!parts[2].is_empty());
        assert!(!reply.contains('\r'));
        assert!(!reply.contains('\n'));
    }

    #[test]
    fn clipboard_discovery_reply_advertises_both_ports() {
        let reply = discovery_reply_v2(47800, 47802);
        let parts: Vec<&str> = reply.splitn(4, ' ').collect();
        assert_eq!(parts.len(), 4, "reply must be PREFIX PORT CLIP_PORT HOST");
        assert_eq!(parts[0], "PALMFORGE_HOST_V2");
        assert_eq!(parts[1], "47800");
        assert_eq!(parts[2], "47802");
        assert!(!parts[3].is_empty());
    }
}
