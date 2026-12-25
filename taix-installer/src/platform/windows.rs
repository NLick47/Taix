use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use std::io;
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
        stop_process_named(name)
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
        processes_named(name).is_some_and(|processes| !processes.is_empty())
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

type Handle = *mut c_void;

const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;
const ERROR_NO_MORE_FILES: i32 = 18;

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
    fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn CloseHandle(handle: Handle) -> i32;
}

struct OwnedHandle(Handle);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Debug, Clone)]
struct ProcessInfo {
    pid: u32,
    name: String,
}

fn list_processes_native() -> io::Result<Vec<ProcessInfo>> {
    let raw_snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw_snapshot.is_null() || raw_snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = OwnedHandle(raw_snapshot);

    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;

    let mut ok = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
            return Ok(Vec::new());
        }
        return Err(err);
    }

    let mut processes = Vec::new();
    loop {
        let len = entry
            .sz_exe_file
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(entry.sz_exe_file.len());
        let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
        processes.push(ProcessInfo {
            pid: entry.th32_process_id,
            name,
        });

        ok = unsafe { Process32NextW(snapshot.0, &mut entry) };
        if ok == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
                break;
            }
            return Err(err);
        }
    }

    Ok(processes)
}

fn parse_tasklist_processes(stdout: &str) -> Vec<ProcessInfo> {
    let mut processes = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('"') {
            continue;
        }
        let mut cols = line.split("\",\"");
        let image = cols.next().unwrap_or_default().trim_matches('"').trim();
        let Some(pid) = cols.next().map(|s| s.trim_matches('"').trim()) else {
            continue;
        };
        if image.is_empty() {
            continue;
        }
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        processes.push(ProcessInfo {
            pid,
            name: image.to_string(),
        });
    }
    processes
}

fn list_processes() -> Option<Vec<ProcessInfo>> {
    if let Ok(processes) = list_processes_native() {
        return Some(processes);
    }

    let output = silent_cmd("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(parse_tasklist_processes(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn processes_named(name: &str) -> Option<Vec<ProcessInfo>> {
    let target = format!("{name}.exe");
    list_processes().map(|processes| {
        processes
            .into_iter()
            .filter(|process| process.name.eq_ignore_ascii_case(&target))
            .collect()
    })
}

fn is_plugin_process_name(name: &str) -> bool {
    const PREFIX: &str = "taix-plugin-";
    const SUFFIX: &str = ".exe";
    let lower = name.to_ascii_lowercase();
    lower.starts_with(PREFIX)
        && lower.ends_with(SUFFIX)
        && lower.len() > PREFIX.len() + SUFFIX.len()
}

fn plugin_processes() -> Option<Vec<ProcessInfo>> {
    list_processes().map(|processes| {
        processes
            .into_iter()
            .filter(|process| is_plugin_process_name(&process.name))
            .collect()
    })
}

fn terminate_process(pid: u32) -> io::Result<()> {
    let raw_handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
    if raw_handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = OwnedHandle(raw_handle);

    let ok = unsafe { TerminateProcess(handle.0, 1) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    let _ = unsafe { WaitForSingleObject(handle.0, 2_000) };
    Ok(())
}

fn stop_process_named(name: &str) -> Result<bool> {
    match processes_named(name) {
        Some(processes) => {
            if processes.is_empty() {
                return Ok(false);
            }
            for process in processes {
                let _ = terminate_process(process.pid);
            }
            Ok(true)
        }
        None => {
            let output = silent_cmd("taskkill")
                .args(["/F", "/IM", &format!("{name}.exe")])
                .output()
                .context("Failed to run taskkill")?;
            Ok(output.status.success())
        }
    }
}

/// taix-plugin-<id>.exe 由 shell 拉起，SDK 侧不会自行退出；安装/更新/卸载前必须显式结束
pub fn stop_plugin_processes() {
    match plugin_processes() {
        Some(processes) => {
            for process in processes {
                let _ = terminate_process(process.pid);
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
pub fn is_plugin_process_running() -> bool {
    plugin_processes().is_some_and(|processes| !processes.is_empty())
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
    fn parses_processes_from_tasklist_csv() {
        let stdout = "\"taix-plugin-reminder.exe\",\"1234\",\"Console\",\"1\",\"10,000 K\"\r\n\
\"Taix.exe\",\"5678\",\"Console\",\"1\",\"20,000 K\"\r\n\
\"taix-plugin-demo.exe\",\"4321\",\"Console\",\"1\",\"5,000 K\"\r\n";
        let processes = parse_tasklist_processes(stdout);
        let pids: Vec<u32> = processes.iter().map(|p| p.pid).collect();
        assert_eq!(pids, vec![1234, 5678, 4321]);
    }

    #[test]
    fn matches_only_plugin_executables() {
        assert!(is_plugin_process_name("taix-plugin-reminder.exe"));
        assert!(is_plugin_process_name("TAIX-PLUGIN-DEMO.EXE"));
        assert!(!is_plugin_process_name("taix-plugin-.exe"));
        assert!(!is_plugin_process_name("taix-plugin-reminder"));
        assert!(!is_plugin_process_name("taix-installer.exe"));
        assert!(!is_plugin_process_name("Taix.exe"));
    }
}
