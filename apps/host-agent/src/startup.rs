//! Per-user, opt-in Windows auto-start through a Startup-folder shortcut.
//!
//! No registry value, service, scheduled task, or administrator permission is
//! used.  The single `.lnk` exists only while the user has the setting enabled.

use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const SHORTCUT_FILE: &str = "PalmForge.lnk";
const SHORTCUT_DESCRIPTION: &str = "PalmForge 主机端";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn startup_folder() -> Result<PathBuf, String> {
    let appdata =
        std::env::var_os("APPDATA").ok_or_else(|| "无法找到当前用户的 APPDATA 目录".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup"))
}

fn shortcut_path() -> Result<PathBuf, String> {
    Ok(startup_folder()?.join(SHORTCUT_FILE))
}

pub fn is_enabled() -> bool {
    shortcut_path().map(|path| path.is_file()).unwrap_or(false)
}

/// Refreshes the shortcut target if auto-start is enabled and the executable
/// was moved or rebuilt between launches.
pub fn refresh_if_enabled() {
    if !is_enabled() {
        return;
    }
    if let Err(error) = write_shortcut() {
        eprintln!("[startup] cannot refresh the startup shortcut: {error}");
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = shortcut_path()?;
    if enabled {
        write_shortcut_at(&path)
    } else {
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("移除开机自启动快捷方式失败：{error}")),
        }
    }
}

fn write_shortcut() -> Result<(), String> {
    let path = shortcut_path()?;
    write_shortcut_at(&path)
}

fn write_shortcut_at(path: &Path) -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("无法确定当前程序路径：{error}"))?;
    create_shortcut(path, &executable, SHORTCUT_DESCRIPTION)
}

fn create_shortcut(path: &Path, executable: &Path, description: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法创建启动文件夹：{error}"))?;
    }
    let working_directory = executable
        .parent()
        .ok_or_else(|| "无法确定当前程序所在目录".to_string())?;
    let icon = format!("{},0", executable.display());
    let script = r#"$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($env:PALMFORGE_STARTUP_LINK)
$shortcut.TargetPath = $env:PALMFORGE_STARTUP_TARGET
$shortcut.WorkingDirectory = $env:PALMFORGE_STARTUP_DIR
$shortcut.IconLocation = $env:PALMFORGE_STARTUP_ICON
$shortcut.Description = $env:PALMFORGE_STARTUP_DESC
$shortcut.WindowStyle = 1
$shortcut.Save()
"#;
    let powershell = powershell_path();
    let output = Command::new(powershell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("PALMFORGE_STARTUP_LINK", path)
        .env("PALMFORGE_STARTUP_TARGET", executable)
        .env("PALMFORGE_STARTUP_DIR", working_directory)
        .env("PALMFORGE_STARTUP_ICON", icon)
        .env("PALMFORGE_STARTUP_DESC", description)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法运行 Windows 快捷方式组件：{error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            format!("创建开机自启动快捷方式失败（退出码 {}）", output.status)
        } else {
            format!("创建开机自启动快捷方式失败：{detail}")
        });
    }
    if !path.is_file() {
        return Err("创建开机自启动快捷方式后未找到快捷方式文件".into());
    }
    Ok(())
}

fn powershell_path() -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("powershell.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_per_user_style_shortcut_file_in_a_temp_directory() {
        let directory =
            std::env::temp_dir().join(format!("palmforge-startup-test-{}", std::process::id()));
        let link = directory.join("test.lnk");
        let target = std::env::current_exe().expect("current test executable");
        create_shortcut(&link, &target, "PalmForge test")
            .expect("create Windows shortcut through WScript.Shell");
        assert!(link.is_file());
        assert!(fs::metadata(&link).expect("shortcut metadata").len() > 0);
        let _ = fs::remove_dir_all(directory);
    }
}
