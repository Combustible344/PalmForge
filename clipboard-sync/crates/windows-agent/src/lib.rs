//! Windows clipboard agent: local history plus a persistent connection to the
//! PalmForge clipboard broker.
//!
//! The same crate is used in two ways:
//!   * linked into PalmForge's host GUI, which starts/stops it explicitly;
//!   * built as a standalone `palmforge-clipboard-agent.exe`.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use palmforge_clipboard_protocol::{
    read_frame, write_frame, ClientInfo, ClientMessage, Entry, ServerMessage, PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod clipboard_win;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const RETRY_DELAY: Duration = Duration::from_millis(700);

#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// Clipboard broker address, for example `127.0.0.1:47810` or a hostname.
    pub service: String,
    pub room: String,
    pub device_name: String,
    /// Directory containing `agent-state.json`.
    pub data_dir: PathBuf,
}

impl AgentConfig {
    pub fn new(service: impl Into<String>, room: impl Into<String>, device_name: impl Into<String>, data_dir: PathBuf) -> Self {
        Self {
            service: service.into(),
            room: room.into(),
            device_name: device_name.into(),
            data_dir,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EntrySummary {
    pub id: String,
    pub kind: String,
    pub mime: String,
    pub preview: String,
    pub origin_id: String,
    pub origin_name: String,
    pub created_at: i64,
    pub is_head: bool,
}

#[derive(Debug, Clone)]
pub struct AgentSnapshot {
    pub connected: bool,
    pub status: String,
    pub service: String,
    pub room: String,
    pub device_name: String,
    pub client_id: String,
    pub revision: u64,
    pub entries: Vec<EntrySummary>,
    pub clients: Vec<ClientInfo>,
}

struct AgentShared {
    config: AgentConfig,
    client_id: String,
    state_path: PathBuf,
    core: Mutex<AgentCore>,
    clipboard_write_lock: Mutex<()>,
    suppressed_sequence: AtomicU32,
    stop: AtomicBool,
    control_stream: Mutex<Option<TcpStream>>,
}

struct AgentCore {
    entries: Vec<Entry>,
    revision: u64,
    clients: Vec<ClientInfo>,
    connected: bool,
    handshaking: bool,
    pending_during_handshake: Vec<Entry>,
    pending_own_ids: HashSet<String>,
    outgoing: Option<Sender<ClientMessage>>,
    status: String,
}

#[derive(Serialize, Deserialize, Default)]
struct PersistedAgent {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    entries: Vec<Entry>,
}

/// A running Windows clipboard agent.  Dropping it stops its clipboard
/// listener and broker connection.
pub struct ClipboardAgent {
    shared: Arc<AgentShared>,
    clipboard_hwnd: isize,
    clipboard_thread: Mutex<Option<JoinHandle<()>>>,
    network_thread: Mutex<Option<JoinHandle<()>>>,
    stopped: AtomicBool,
}

impl ClipboardAgent {
    pub fn start(mut config: AgentConfig) -> Result<Self, String> {
        if !cfg!(windows) {
            return Err("the clipboard agent is only available on Windows".into());
        }
        config.service = config.service.trim().to_string();
        config.room = config.room.trim().to_string();
        config.device_name = config.device_name.trim().to_string();
        if config.service.is_empty() {
            return Err("剪贴板服务者地址不能为空".into());
        }
        if config.room.is_empty() {
            config.room = "default".into();
        }
        if config.device_name.is_empty() {
            config.device_name = default_device_name();
        }
        fs::create_dir_all(&config.data_dir)
            .map_err(|error| format!("无法创建剪贴板数据目录：{error}"))?;
        let state_path = config.data_dir.join("agent-state.json");
        let mut persisted = load_agent_state(&state_path)?;
        let mut save_initial = false;
        if persisted.client_id.trim().is_empty() {
            persisted.client_id = format!(
                "windows-{:x}-{:x}",
                now_nanos(),
                std::process::id()
            );
            save_initial = true;
        }
        if save_initial {
            save_agent_state(&state_path, &persisted)?;
        }

        let shared = Arc::new(AgentShared {
            config,
            client_id: persisted.client_id,
            state_path,
            core: Mutex::new(AgentCore {
                entries: persisted.entries,
                revision: 0,
                clients: Vec::new(),
                connected: false,
                handshaking: false,
                pending_during_handshake: Vec::new(),
                pending_own_ids: HashSet::new(),
                outgoing: None,
                status: "未连接".into(),
            }),
            clipboard_write_lock: Mutex::new(()),
            suppressed_sequence: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            control_stream: Mutex::new(None),
        });

        let (ready_tx, ready_rx) = mpsc::channel();
        let clipboard_thread = clipboard_win::spawn_listener(Arc::clone(&shared), ready_tx)
            .map_err(|error| format!("无法启动剪贴板监听：{error}"))?;
        let hwnd = match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(hwnd)) => hwnd,
            Ok(Err(error)) => {
                shared.stop.store(true, Ordering::SeqCst);
                let _ = clipboard_thread.join();
                return Err(error);
            }
            Err(_) => {
                shared.stop.store(true, Ordering::SeqCst);
                return Err("启动剪贴板监听超时".into());
            }
        };

        let network_shared = Arc::clone(&shared);
        let network_thread = thread::Builder::new()
            .name("palmforge-clipboard-network".into())
            .spawn(move || network_loop(network_shared))
            .map_err(|error| format!("无法启动剪贴板网络线程：{error}"))?;

        Ok(Self {
            shared,
            clipboard_hwnd: hwnd,
            clipboard_thread: Mutex::new(Some(clipboard_thread)),
            network_thread: Mutex::new(Some(network_thread)),
            stopped: AtomicBool::new(false),
        })
    }

    pub fn snapshot(&self) -> AgentSnapshot {
        let core = lock_core(&self.shared);
        AgentSnapshot {
            connected: core.connected,
            status: core.status.clone(),
            service: self.shared.config.service.clone(),
            room: self.shared.config.room.clone(),
            device_name: self.shared.config.device_name.clone(),
            client_id: self.shared.client_id.clone(),
            revision: core.revision,
            clients: core.clients.clone(),
            entries: core
                .entries
                .iter()
                .enumerate()
                .map(|(index, entry)| summarize_entry(entry, index == 0))
                .collect(),
        }
    }

    /// Writes a historical container entry into the local Windows clipboard
    /// without creating a new entry.
    pub fn select_entry(&self, id: &str) -> Result<(), String> {
        let entry = {
            let core = lock_core(&self.shared);
            core.entries
                .iter()
                .find(|entry| entry.id == id)
                .cloned()
                .ok_or_else(|| "共享容器中已没有该条目".to_string())?
        };
        apply_entry_to_clipboard(&self.shared, &entry)
    }

    pub fn delete_entry(&self, id: &str) -> Result<(), String> {
        let sender = {
            let core = lock_core(&self.shared);
            if !core.connected {
                return Err("尚未连接服务者，不能删除共享条目".into());
            }
            if !core.entries.iter().any(|entry| entry.id == id) {
                return Err("共享容器中已没有该条目".into());
            }
            core.outgoing
                .clone()
                .ok_or_else(|| "剪贴板连接尚未就绪".to_string())?
        };
        sender
            .send(ClientMessage::Delete { id: id.to_string() })
            .map_err(|_| "剪贴板连接已断开".to_string())
    }

    pub fn clear(&self) -> Result<(), String> {
        let sender = {
            let core = lock_core(&self.shared);
            if !core.connected {
                return Err("尚未连接服务者，不能清空共享容器".into());
            }
            if core.entries.is_empty() {
                return Err("共享容器已经是空的".into());
            }
            core.outgoing
                .clone()
                .ok_or_else(|| "剪贴板连接尚未就绪".to_string())?
        };
        sender
            .send(ClientMessage::Clear)
            .map_err(|_| "剪贴板连接已断开".to_string())
    }

    pub fn stop(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(stream) = lock_control(&self.shared).take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        clipboard_win::post_close(self.clipboard_hwnd);
        if let Some(handle) = self
            .network_thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = handle.join();
        }
        if let Some(handle) = self
            .clipboard_thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = handle.join();
        }
        let mut core = lock_core(&self.shared);
        core.connected = false;
        core.handshaking = false;
        core.outgoing = None;
        core.pending_during_handshake.clear();
        core.pending_own_ids.clear();
        core.status = "已停止".into();
    }
}

impl Drop for ClipboardAgent {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock_core(shared: &AgentShared) -> std::sync::MutexGuard<'_, AgentCore> {
    shared
        .core
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_control(shared: &AgentShared) -> std::sync::MutexGuard<'_, Option<TcpStream>> {
    shared
        .control_stream
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Windows PC".into())
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn new_entry_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        "win-{:x}-{:x}",
        now_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn load_agent_state(path: &std::path::Path) -> Result<PersistedAgent, String> {
    match fs::read(path) {
        Ok(bytes) => {
            if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
                return Ok(PersistedAgent::default());
            }
            serde_json::from_slice(&bytes)
                .map_err(|error| format!("无法解析剪贴板本地状态 {}：{error}", path.display()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PersistedAgent::default()),
        Err(error) => Err(format!("无法读取剪贴板本地状态：{error}")),
    }
}

fn save_agent_state(path: &std::path::Path, persisted: &PersistedAgent) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(persisted).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    if path.exists() {
        let backup = path.with_extension("json.bak");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(path, &backup);
        match fs::rename(&temp, path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
            }
            Err(error) => {
                let _ = fs::rename(&backup, path);
                return Err(error.to_string());
            }
        }
    } else {
        fs::rename(&temp, path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn persist_entries(shared: &AgentShared, entries: &[Entry]) {
    let persisted = PersistedAgent {
        client_id: shared.client_id.clone(),
        entries: entries.to_vec(),
    };
    if let Err(error) = save_agent_state(&shared.state_path, &persisted) {
        eprintln!("[clipboard-agent] warning: cannot save local state: {error}");
    }
}

fn text_preview(data: &str) -> String {
    let mut preview = String::new();
    for character in data.chars() {
        if preview.chars().count() >= 80 {
            preview.push('…');
            break;
        }
        preview.push(if character == '\n' || character == '\r' {
            ' '
        } else {
            character
        });
    }
    if preview.trim().is_empty() {
        preview = "(空文本)".into();
    }
    preview
}

fn summarize_entry(entry: &Entry, is_head: bool) -> EntrySummary {
    let preview = match entry.kind.as_str() {
        "text" => text_preview(&entry.data),
        "image" => "[图片]".to_string(),
        other => format!("[{other}]"),
    };
    EntrySummary {
        id: entry.id.clone(),
        kind: entry.kind.clone(),
        mime: entry.mime.clone(),
        preview,
        origin_id: entry.origin_id.clone(),
        origin_name: entry.origin_name.clone(),
        created_at: entry.created_at,
        is_head,
    }
}

fn connected_status(service: &str, clients: usize) -> String {
    format!("已连接服务者 {service} · 在线 {clients} 台")
}

fn connect_to_service(service: &str) -> Result<TcpStream, String> {
    let addresses = service
        .to_socket_addrs()
        .map_err(|error| format!("无法解析服务地址：{error}"))?;
    let mut last_error = "服务地址没有可用结果".to_string();
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = error.to_string(),
        }
    }
    Err(format!("无法连接 {service}：{last_error}"))
}

fn sleep_unless_stopped(shared: &AgentShared, duration: Duration) {
    let deadline = std::time::Instant::now() + duration;
    while !shared.stop.load(Ordering::SeqCst) {
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(100)));
    }
}

fn network_loop(shared: Arc<AgentShared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        {
            let mut core = lock_core(&shared);
            core.connected = false;
            core.handshaking = false;
            core.outgoing = None;
            core.pending_during_handshake.clear();
            core.pending_own_ids.clear();
            core.status = format!("正在连接 {}…", shared.config.service);
        }
        match connect_to_service(&shared.config.service) {
            Ok(stream) => {
                if let Err(error) = run_connection(&shared, stream) {
                    if !shared.stop.load(Ordering::SeqCst) {
                        let mut core = lock_core(&shared);
                        let was_connecting = !core.connected;
                        core.connected = false;
                        core.handshaking = false;
                        core.outgoing = None;
                        core.pending_own_ids.clear();
                        core.pending_during_handshake.clear();
                        if was_connecting {
                            core.status = format!("连接失败：{error}；正在重试…");
                        } else {
                            core.status = "连接断开，正在重试…".into();
                        }
                    }
                }
                let control = lock_control(&shared).take();
                if let Some(stream) = control {
                    let _ = stream.shutdown(Shutdown::Both);
                }
                if !shared.stop.load(Ordering::SeqCst) {
                    let mut core = lock_core(&shared);
                    core.connected = false;
                    core.handshaking = false;
                    core.outgoing = None;
                    core.pending_own_ids.clear();
                    core.pending_during_handshake.clear();
                    if core.status.starts_with("已连接") {
                        core.status = "连接断开，正在重试…".into();
                    }
                }
            }
            Err(error) => {
                if !shared.stop.load(Ordering::SeqCst) {
                    let mut core = lock_core(&shared);
                    core.status = format!("{error}；正在重试…");
                }
            }
        }
        sleep_unless_stopped(&shared, RETRY_DELAY);
    }
}

fn run_connection(shared: &AgentShared, mut reader: TcpStream) -> Result<(), String> {
    reader.set_nodelay(true).map_err(|error| error.to_string())?;
    reader
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|error| error.to_string())?;
    let mut write_stream = reader.try_clone().map_err(|error| error.to_string())?;
    {
        let control = reader.try_clone().map_err(|error| error.to_string())?;
        *lock_control(shared) = Some(control);
    }

    let hello_history = {
        let mut core = lock_core(shared);
        core.connected = false;
        core.handshaking = true;
        core.outgoing = None;
        core.pending_during_handshake.clear();
        core.pending_own_ids.clear();
        core.status = format!("正在连接 {}…", shared.config.service);
        core.entries.clone()
    };
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        room: shared.config.room.clone(),
        client_id: shared.client_id.clone(),
        device_name: shared.config.device_name.clone(),
        platform: "windows".into(),
        history: hello_history,
    };
    write_frame(&mut write_stream, &hello).map_err(|error| format!("发送握手失败：{error}"))?;

    let first: ServerMessage =
        read_frame(&mut reader).map_err(|error| format!("读取握手响应失败：{error}"))?;
    let snapshot = match first {
        ServerMessage::Snapshot {
            protocol,
            revision,
            entries,
            clients,
            ..
        } => {
            if protocol != PROTOCOL_VERSION {
                return Err(format!("服务者协议版本不兼容：{protocol}"));
            }
            (revision, entries, clients)
        }
        ServerMessage::Error { message } => return Err(format!("服务者拒绝：{message}")),
        other => return Err(format!("意外的握手响应：{other:?}")),
    };
    let (snapshot_revision, snapshot_entries, snapshot_clients) = snapshot;

    let (outgoing_tx, outgoing_rx) = mpsc::channel::<ClientMessage>();
    thread::Builder::new()
        .name("palmforge-clipboard-writer".into())
        .spawn(move || writer_loop(outgoing_rx, write_stream))
        .map_err(|error| format!("无法启动剪贴板写入线程：{error}"))?;

    let mut apply_after_lock = None;
    {
        let mut core = lock_core(shared);
        core.entries = snapshot_entries;
        let pending = std::mem::take(&mut core.pending_during_handshake);
        for entry in &pending {
            core.entries.insert(0, entry.clone());
            core.pending_own_ids.insert(entry.id.clone());
        }
        core.revision = snapshot_revision;
        core.clients = snapshot_clients;
        core.connected = true;
        core.handshaking = false;
        core.outgoing = Some(outgoing_tx.clone());
        core.status = connected_status(&shared.config.service, core.clients.len());
        if pending.is_empty() {
            if let Some(head) = core.entries.first() {
                if head.origin_id != shared.client_id {
                    apply_after_lock = Some(head.clone());
                }
            }
        }
        // Queue handshake-window copies while still holding the core lock so a
        // new local copy cannot overtake them in the writer channel.
        for entry in pending {
            let _ = outgoing_tx.send(ClientMessage::Insert { entry });
        }
        persist_entries(shared, &core.entries);
    }
    if let Some(entry) = apply_after_lock {
        if let Err(error) = apply_entry_to_clipboard(shared, &entry) {
            eprintln!("[clipboard-agent] applying remote head failed: {error}");
        }
    }
    drop(outgoing_tx);
    reader
        .set_read_timeout(None)
        .map_err(|error| error.to_string())?;

    loop {
        let message: ServerMessage = read_frame(&mut reader).map_err(|error| error.to_string())?;
        let apply = handle_server_message(shared, message);
        if let Some(entry) = apply {
            if let Err(error) = apply_entry_to_clipboard(shared, &entry) {
                eprintln!("[clipboard-agent] applying remote entry failed: {error}");
            }
        }
    }
}

fn writer_loop(receiver: Receiver<ClientMessage>, mut stream: TcpStream) {
    while let Ok(message) = receiver.recv() {
        if let Err(error) = write_frame(&mut stream, &message) {
            eprintln!("[clipboard-agent] broker write failed: {error}");
            let _ = stream.shutdown(Shutdown::Both);
            break;
        }
    }
}

fn handle_server_message(shared: &AgentShared, message: ServerMessage) -> Option<Entry> {
    let mut apply_after_lock = None;
    let mut save = false;
    let mut core = lock_core(shared);
    match message {
        ServerMessage::Insert {
            revision,
            entry,
            front,
        } => {
            core.revision = revision;
            let own_pending = core.pending_own_ids.remove(&entry.id);
            let existing = core.entries.iter().any(|current| current.id == entry.id);
            if front {
                if !existing {
                    if !own_pending && entry.origin_id != shared.client_id {
                        if core.pending_own_ids.is_empty() {
                            apply_after_lock = Some(entry.clone());
                        }
                    }
                    core.entries.insert(0, entry);
                    save = true;
                }
            } else if !existing {
                core.entries.push(entry);
                save = true;
            }
        }
        ServerMessage::Delete { revision, ids } => {
            core.revision = revision;
            let before = core.entries.len();
            core.entries.retain(|entry| !ids.iter().any(|id| id == &entry.id));
            save = core.entries.len() != before;
        }
        ServerMessage::Clear { revision } => {
            core.revision = revision;
            if !core.entries.is_empty() {
                core.entries.clear();
                save = true;
            }
        }
        ServerMessage::Presence { clients } => {
            core.clients = clients;
            if core.connected {
                core.status = connected_status(&shared.config.service, core.clients.len());
            }
            return None;
        }
        ServerMessage::Error { message } => {
            // For example a duplicate/tombstoned id.  Clear pending markers so
            // remote clipboard updates are not suppressed forever.
            core.pending_own_ids.clear();
            eprintln!("[clipboard-agent] broker error: {message}");
            return None;
        }
        ServerMessage::Snapshot { .. } => {
            eprintln!("[clipboard-agent] ignoring an unexpected snapshot event");
            return None;
        }
    }
    if save {
        persist_entries(shared, &core.entries);
    }
    apply_after_lock
}

fn handle_local_content(
    shared: &Arc<AgentShared>,
    content: clipboard_win::ClipboardContent,
    seed: bool,
) {
    let entry = match content {
        clipboard_win::ClipboardContent::Empty => return,
        clipboard_win::ClipboardContent::Text(text) => {
            if text.is_empty() || text.contains('\0') {
                return;
            }
            let mut meta = std::collections::BTreeMap::new();
            meta.insert("platform".into(), "windows".into());
            Entry {
                id: new_entry_id(),
                kind: "text".into(),
                mime: "text/plain".into(),
                encoding: "utf8".into(),
                data: text,
                meta,
                origin_id: shared.client_id.clone(),
                origin_name: shared.config.device_name.clone(),
                created_at: now_millis(),
            }
        }
        clipboard_win::ClipboardContent::Image(png) => {
            if png.is_empty() {
                return;
            }
            let mut meta = std::collections::BTreeMap::new();
            meta.insert("platform".into(), "windows".into());
            Entry {
                id: new_entry_id(),
                kind: "image".into(),
                mime: "image/png".into(),
                encoding: "base64".into(),
                data: STANDARD.encode(png),
                meta,
                origin_id: shared.client_id.clone(),
                origin_name: shared.config.device_name.clone(),
                created_at: now_millis(),
            }
        }
    };

    let mut core = lock_core(shared);
    if seed {
        if let Some(head) = core.entries.first() {
            if head.kind == entry.kind
                && head.mime == entry.mime
                && head.encoding == entry.encoding
                && head.data == entry.data
            {
                return;
            }
        }
    }
    core.entries.insert(0, entry.clone());
    if core.handshaking {
        core.pending_during_handshake.push(entry.clone());
    }
    if core.connected {
        core.pending_own_ids.insert(entry.id.clone());
        if let Some(sender) = &core.outgoing {
            if sender
                .send(ClientMessage::Insert {
                    entry: entry.clone(),
                })
                .is_err()
            {
                // The reader thread will mark the connection disconnected; the
                // entry remains in local history and is uploaded on reconnect.
            }
        }
    }
    persist_entries(shared, &core.entries);
}

fn apply_entry_to_clipboard(shared: &AgentShared, entry: &Entry) -> Result<(), String> {
    let _guard = shared
        .clipboard_write_lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match entry.kind.as_str() {
        "text" => clipboard_win::write_text(&entry.data),
        "image" => {
            let bytes = STANDARD
                .decode(entry.data.as_bytes())
                .map_err(|error| format!("图片数据不是有效 base64：{error}"))?;
            clipboard_win::write_image(&bytes)
        }
        other => Err(format!("暂不支持将类型 {other} 写入系统剪贴板")),
    }?;
    let sequence = clipboard_win::sequence_number();
    shared.suppressed_sequence.store(sequence, Ordering::SeqCst);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn entry(data: &str) -> Entry {
        Entry {
            id: "e".into(),
            kind: "text".into(),
            mime: "text/plain".into(),
            encoding: "utf8".into(),
            data: data.into(),
            meta: BTreeMap::new(),
            origin_id: "pc".into(),
            origin_name: "PC".into(),
            created_at: 1,
        }
    }

    #[test]
    fn previews_are_single_line_and_trailing_characters_stop_at_the_limit() {
        let summary = summarize_entry(&entry("hello\nworld\r\nnext"), true);
        assert_eq!(summary.preview, "hello world  next");
        assert!(summary.is_head);
        assert_eq!(summary.origin_name, "PC");

        let long = "x".repeat(200);
        let preview = summarize_entry(&entry(&long), false).preview;
        assert_eq!(preview.chars().count(), 81);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn image_summary_does_not_decode_the_payload() {
        let mut image = entry("not-a-real-image");
        image.kind = "image".into();
        image.mime = "image/png".into();
        image.encoding = "base64".into();
        let summary = summarize_entry(&image, false);
        assert_eq!(summary.preview, "[图片]");
        assert_eq!(summary.mime, "image/png");
    }
}
