use anyhow::{bail, Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use super::{Platform, CREATE_NO_WINDOW};

fn silent_cmd(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

impl Platform for () {
    fn create_shortcut(target: &Path, shortcut: &Path, _name: &str) -> Result<()> {
        create_shortcut_via_powershell(target, shortcut)
    }

    fn remove_shortcut(shortcut: &Path) -> Result<()> {
        if shortcut.exists() {
            std::fs::remove_file(shortcut)
                .with_context(|| format!("Failed to remove shortcut: {}", shortcut.display()))?;
        }
        Ok(())
    }

    fn register_startup(exe_path: &Path, _name: &str) -> anyhow::Result<()> {
        let exe_str = exe_path.to_str().context("Invalid exe path")?;

        let shell_output = silent_cmd(exe_str)
            .arg("install")
            .output()
            .context("Failed to run taix-shell install")?;

        if !shell_output.status.success() {
            bail!(
                "Failed to register startup (taix-shell install): {}",
                String::from_utf8_lossy(&shell_output.stderr)
            );
        }
        Ok(())
    }

    fn unregister_startup(name: &str) -> anyhow::Result<()> {
        let install_dir = Self::default_install_dir();
        let shell_exe = install_dir.join("taix-shell.exe");

        if shell_exe.exists() {
            let output = silent_cmd(&shell_exe.to_string_lossy())
                .arg("uninstall")
                .output();

            if let Ok(output) = output {
                if output.status.success() {
                    return Ok(());
                }
            }
        }

        let _ = silent_cmd("schtasks")
            .args(["/DELETE", "/F", "/TN", name])
            .output();

        Ok(())
    }

    fn stop_scheduled_task(name: &str) {
        let _ = silent_cmd("schtasks")
            .args(["/END", "/TN", name])
            .output();
    }

    fn stop_process(name: &str) -> Result<bool> {
        let output = silent_cmd("taskkill")
            .args(["/F", "/IM", &format!("{}.exe", name)])
            .output()
            .context("Failed to run taskkill")?;

        Ok(output.status.success())
    }

    fn start_process(exe_path: &Path) -> Result<()> {
        let exe_str = exe_path.to_str().context("Invalid exe path")?;
        let work_dir = exe_path
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or(".");

        std::process::Command::new(exe_str)
            .current_dir(work_dir)
            .spawn()
            .with_context(|| format!("Failed to start process: {}", exe_str))?;

        Ok(())
    }

    fn is_process_running(name: &str) -> bool {
        let output = silent_cmd("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {}.exe", name), "/NH"])
            .output();

        match output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                stdout.contains(&format!("{}.exe", name))
            }
            Err(_) => false,
        }
    }

    fn default_install_dir() -> PathBuf {
        let program_files = std::env::var("ProgramFiles")
            .unwrap_or_else(|_| r"C:\Program Files".to_string());
        PathBuf::from(program_files).join("Taix")
    }

    fn start_menu_dir() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Roaming"))
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
    }

    fn desktop_dir() -> PathBuf {
        dirs::desktop_dir().unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\Desktop"))
    }
}

fn create_shortcut_via_powershell(target: &Path, shortcut: &Path) -> Result<()> {
    let target_str = target.to_str().context("Invalid target path")?;
    let shortcut_str = shortcut.to_str().context("Invalid shortcut path")?;
    let work_dir = target.parent().and_then(|p| p.to_str()).unwrap_or(".");

    // 显式设置 IconLocation 为 EXE 自身，避免 Windows 图标缓存
    let script = format!(
        r#"
$ws = New-Object -ComObject WScript.Shell
$sc = $ws.CreateShortcut('{}')
$sc.TargetPath = '{}'
$sc.WorkingDirectory = '{}'
$sc.IconLocation = '{}'
$sc.Save()
"#,
        shortcut_str, target_str, work_dir, target_str
    );

    let output = silent_cmd("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .context("Failed to run PowerShell")?;

    if !output.status.success() {
        bail!(
            "Failed to create shortcut: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    Ok(())
}

#[allow(dead_code)]
pub fn remove_defender_exclusion(path: &Path) -> Result<()> {
    let path_str = path.to_str().context("Invalid path")?;

    let _ = silent_cmd("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("Remove-MpPreference -ExclusionPath '{}'", path_str),
        ])
        .output();

    Ok(())
}

#[allow(dead_code)]
pub fn is_elevated() -> bool {
    let output = silent_cmd("net")
        .args(["session"])
        .output();

    match output {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

fn parse_plugin_process_pids(stdout: &str) -> Vec<String> {
    let mut pids = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        let mut cols = line.split("\",\"");
        let image = cols
            .next()
            .unwrap_or("")
            .trim_matches('"')
            .trim()
            .to_ascii_lowercase();
        if !image.starts_with("taix-plugin-") {
            continue;
        }
        let Some(pid) = cols.next().map(|s| s.trim_matches('"').trim()) else {
            continue;
        };
        if !pid.is_empty() && pid.chars().all(|c| c.is_ascii_digit()) {
            pids.push(pid.to_string());
        }
    }
    pids
}

fn plugin_process_pids() -> Option<Vec<String>> {
    let output = silent_cmd("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(parse_plugin_process_pids(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// taix-plugin-<id>.exe 由 shell 拉起，SDK 侧不会自行退出；安装/更新/卸载前必须显式结束
pub fn stop_plugin_processes() {
    match plugin_process_pids() {
        Some(pids) => {
            for pid in pids {
                let _ = silent_cmd("taskkill")
                    .args(["/F", "/PID", &pid])
                    .output();
            }
        }
        None => {
            let _ = silent_cmd("taskkill")
                .args(["/F", "/IM", "taix-plugin-*.exe"])
                .output();
        }
    }
}

/// 是否仍有 taix-plugin-* 进程存活（用于解压前确认旧插件已完全退出）。
/// tasklist 查询失败时按“仍可能有进程”处理，不能把未知状态当成已退出。
pub fn is_plugin_process_running() -> bool {
    plugin_process_pids().map_or(true, |pids| !pids.is_empty())
}

/// 清理插件系统写入的 Toast 通知身份：共享的 Taix.Plugin（install.ps1 注册）
/// 与插件运行时按 id 建的 Taix.Plugin.<id>（taix-notify/src/lib.rs）
pub fn remove_plugin_notification_identity() {
    const AUMID_ROOT: &str = r"HKCU\SOFTWARE\Classes\AppUserModelId";
    const SHARED: &str = "Taix.Plugin";

    if let Ok(output) = silent_cmd("reg").args(["query", AUMID_ROOT]).output() {
        if output.status.success() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                // reg query 输出子键的完整路径；值行带类型/数据，必然含空白
                let name = line.trim().rsplit('\\').next().unwrap_or_default();
                if name.is_empty() || name.contains(char::is_whitespace) {
                    continue;
                }
                let is_plugin_identity =
                    name == SHARED || name.starts_with(concat!("Taix.Plugin", "."));
                if is_plugin_identity {
                    let _ = silent_cmd("reg")
                        .args(["delete", &format!(r"{AUMID_ROOT}\{name}"), "/f"])
                        .output();
                }
            }
        }
    }

    // 通知图标与 AUMID 成对落盘，首次发通知时会重新生成
    if let Some(local) = dirs::data_local_dir() {
        let dir = local.join("Taix").join("plugin-icons");
        if dir.exists() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plugin_pids_from_tasklist_csv() {
        let stdout = "\"taix-plugin-reminder.exe\",\"1234\",\"Console\",\"1\",\"10,000 K\"\r\n\
\"Taix.exe\",\"5678\",\"Console\",\"1\",\"20,000 K\"\r\n\
\"taix-plugin-demo.exe\",\"4321\",\"Console\",\"1\",\"5,000 K\"\r\n";
        assert_eq!(
            parse_plugin_process_pids(stdout),
            vec!["1234".to_string(), "4321".to_string()]
        );
    }
}
