//! Optional PalmForge integration point for the independent clipboard module.
//!
//! The host owns only the enable flag, broker address, room and device name.
//! All clipboard capture, history, protocol and broker connection logic lives
//! in the `palmforge-clipboard-agent` module.

use palmforge_clipboard_agent::{AgentConfig, ClipboardAgent, EntrySummary};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSettings {
    pub clipboard_enabled: bool,
    pub clipboard_service: String,
    pub clipboard_room: String,
    pub clipboard_device: String,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            clipboard_enabled: false,
            clipboard_service: "127.0.0.1:47810".to_string(),
            clipboard_room: "default".to_string(),
            clipboard_device: default_device_name(),
        }
    }
}

pub struct ClipboardView {
    pub enabled: bool,
    pub connected: bool,
    pub status: String,
    pub service: String,
    pub room: String,
    pub entries: Vec<EntrySummary>,
    pub client_names: Vec<String>,
}

struct RuntimeState {
    settings: HostSettings,
    agent: Option<ClipboardAgent>,
    last_error: Option<String>,
}

static RUNTIME: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

fn runtime() -> &'static Mutex<RuntimeState> {
    RUNTIME.get_or_init(|| {
        Mutex::new(RuntimeState {
            settings: load_settings(),
            agent: None,
            last_error: None,
        })
    })
}

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Windows PC".to_string())
}

fn data_root() -> PathBuf {
    if let Some(path) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(path).join("PalmForge");
    }
    if let Some(path) = std::env::var_os("APPDATA") {
        return PathBuf::from(path).join("PalmForge");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("PalmForge")
}

pub fn settings_path() -> PathBuf {
    data_root().join("host-settings.json")
}

fn agent_data_dir() -> PathBuf {
    data_root().join("clipboard-agent")
}

fn load_settings() -> HostSettings {
    let path = settings_path();
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<HostSettings>(&bytes) {
            Ok(settings) => settings,
            Err(error) => {
                eprintln!(
                    "warning: cannot parse {}: {error}; using default clipboard settings",
                    path.display()
                );
                HostSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => HostSettings::default(),
        Err(error) => {
            eprintln!(
                "warning: cannot read {}: {error}; using default clipboard settings",
                path.display()
            );
            HostSettings::default()
        }
    }
}

fn save_settings(settings: &HostSettings) -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建设置目录失败：{error}"))?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|error| format!("写入设置失败：{error}"))?;
    if path.exists() {
        let backup = path.with_extension("json.bak");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(&path, &backup);
        match fs::rename(&temp, &path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
            }
            Err(error) => {
                let _ = fs::rename(&backup, &path);
                return Err(format!("保存设置失败：{error}"));
            }
        }
    } else {
        fs::rename(&temp, &path).map_err(|error| format!("保存设置失败：{error}"))?;
    }
    Ok(())
}

fn normalize_settings(mut settings: HostSettings) -> Result<HostSettings, String> {
    settings.clipboard_service = settings.clipboard_service.trim().to_string();
    settings.clipboard_room = settings.clipboard_room.trim().to_string();
    settings.clipboard_device = settings.clipboard_device.trim().to_string();
    if settings.clipboard_room.is_empty() {
        settings.clipboard_room = "default".to_string();
    }
    if settings.clipboard_device.is_empty() {
        settings.clipboard_device = default_device_name();
    }
    if settings.clipboard_enabled && settings.clipboard_service.is_empty() {
        return Err("启用剪贴板模块前，请填写服务者地址（例如 192.168.1.10:47810）".into());
    }
    Ok(settings)
}

fn start_agent(state: &mut RuntimeState) {
    // Drop any previous agent first: this stops its clipboard listener and
    // broker connection before the new configuration starts.
    state.agent.take();
    state.last_error = None;
    if !state.settings.clipboard_enabled {
        return;
    }
    let config = AgentConfig::new(
        state.settings.clipboard_service.clone(),
        state.settings.clipboard_room.clone(),
        state.settings.clipboard_device.clone(),
        agent_data_dir(),
    );
    match ClipboardAgent::start(config) {
        Ok(agent) => state.agent = Some(agent),
        Err(error) => state.last_error = Some(error),
    }
}

/// Loads saved settings and starts the optional module when enabled.  Called
/// once from the host entry point, before the GUI or headless server runs.
pub fn init() {
    let mut state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    start_agent(&mut state);
}

pub fn current_settings() -> HostSettings {
    runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .clone()
}

pub fn apply_settings(settings: HostSettings) -> Result<(), String> {
    let settings = normalize_settings(settings)?;
    save_settings(&settings)?;
    let mut state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.settings = settings;
    start_agent(&mut state);
    Ok(())
}

pub fn view() -> ClipboardView {
    let state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let settings = &state.settings;
    let mut view = ClipboardView {
        enabled: settings.clipboard_enabled,
        connected: false,
        status: if settings.clipboard_enabled {
            "正在启动剪贴板模块…".to_string()
        } else {
            "未启用".to_string()
        },
        service: settings.clipboard_service.clone(),
        room: settings.clipboard_room.clone(),
        entries: Vec::new(),
        client_names: Vec::new(),
    };
    if !settings.clipboard_enabled {
        return view;
    }
    match &state.agent {
        Some(agent) => {
            let snapshot = agent.snapshot();
            view.connected = snapshot.connected;
            view.status = snapshot.status;
            view.entries = snapshot.entries;
            view.client_names = snapshot
                .clients
                .into_iter()
                .map(|client| client.device_name)
                .collect();
        }
        None => {
            if let Some(error) = &state.last_error {
                view.status = format!("剪贴板模块无法启动：{error}");
            }
        }
    }
    view
}

pub fn select_entry(id: &str) -> Result<(), String> {
    let state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    running_agent(&state)?
        .select_entry(id)
        .map_err(|error| format!("无法复制剪贴板条目：{error}"))
}

pub fn delete_entry(id: &str) -> Result<(), String> {
    let state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    running_agent(&state)?
        .delete_entry(id)
        .map_err(|error| format!("无法删除剪贴板条目：{error}"))
}

pub fn clear() -> Result<(), String> {
    let state = runtime()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    running_agent(&state)?
        .clear()
        .map_err(|error| format!("无法清空共享剪贴板：{error}"))
}

fn running_agent(state: &RuntimeState) -> Result<&ClipboardAgent, String> {
    if !state.settings.clipboard_enabled {
        return Err("剪贴板模块未启用".into());
    }
    state
        .agent
        .as_ref()
        .ok_or_else(|| "剪贴板模块未运行".to_string())
}
