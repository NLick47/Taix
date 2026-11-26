#[cfg(target_os = "windows")]
pub mod windows;

use std::path::PathBuf;

pub const PROCESSES: &[&str] = &["taix-shell", "taix-server", "taix-monitor-windows", "Taix"];

pub const TASK_NAME: &str = "TaixShell";

/// 安装路径记录文件名
const INSTALL_LOCATION_FILE: &str = "install-location.txt";

/// 获取安装路径记录文件路径
pub fn install_location_file() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"))
        .join("Taix")
        .join(INSTALL_LOCATION_FILE)
}

/// 保存安装路径
pub fn save_install_location(install_dir: &std::path::Path) -> anyhow::Result<()> {
    let location_file = install_location_file();

    if let Some(parent) = location_file.parent() {
        std::fs::create_dir_all(parent)?;
    }

    std::fs::write(&location_file, install_dir.to_string_lossy().as_bytes())?;
    Ok(())
}

/// 读取安装路径
pub fn read_install_location() -> Option<PathBuf> {
    let location_file = install_location_file();

    if !location_file.exists() {
        return None;
    }

    let content = std::fs::read_to_string(&location_file).ok()?;
    let path = PathBuf::from(content.trim());

    // 验证路径有效性
    if path.join("taix-shell.exe").exists() {
        Some(path)
    } else {
        None
    }
}

/// 删除安装路径记录
pub fn remove_install_location() -> anyhow::Result<()> {
    let location_file = install_location_file();

    if location_file.exists() {
        std::fs::remove_file(&location_file)?;
    }

    // 如果父目录为空，也删除
    if let Some(parent) = location_file.parent() {
        if parent.exists() && parent.read_dir().map_or(false, |mut d| d.next().is_none()) {
            std::fs::remove_dir(parent)?;
        }
    }

    Ok(())
}

pub trait Platform {
    fn create_shortcut(
        target: &std::path::Path,
        shortcut: &std::path::Path,
        name: &str,
    ) -> anyhow::Result<()>;

    fn remove_shortcut(shortcut: &std::path::Path) -> anyhow::Result<()>;

    fn register_startup(exe_path: &std::path::Path, name: &str) -> anyhow::Result<()>;

    fn unregister_startup(name: &str) -> anyhow::Result<()>;

    /// 停止计划任务/启动项的看门狗，避免在重新注册期间它再次拉起进程。
    /// 不删除任务定义（删除由 unregister_startup 负责）。
    fn stop_scheduled_task(name: &str);

    fn stop_process(name: &str) -> anyhow::Result<bool>;

    fn start_process(exe_path: &std::path::Path) -> anyhow::Result<()>;

    fn is_process_running(name: &str) -> bool;

    fn default_install_dir() -> PathBuf;

    fn start_menu_dir() -> PathBuf;

    fn desktop_dir() -> PathBuf;
}

/// 隐藏 CLI 参数：GUI 启动时 spawn 清理进程，解析方与 spawn 方共用，避免字符串漂移。
pub(crate) const CLEANUP_ARG: &str = "--cleanup-webview-cache";

/// `WebView2` browser 进程可能稍晚退出，删除临时 UDF 时重试的次数与间隔。
#[cfg(target_os = "windows")]
const DELETE_RETRIES: usize = 10;
#[cfg(target_os = "windows")]
const RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(1);
/// `FILE_ATTRIBUTE_REPARSE_POINT`，用于拒绝 junction/symlink。
#[cfg(target_os = "windows")]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// `CREATE_NO_WINDOW`，避免清理进程闪出控制台窗口。
#[cfg(target_os = "windows")]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 安装器 `WebView` 临时缓存根目录；生产者与清理方共用，避免路径约定漂移。
#[cfg(target_os = "windows")]
fn webview_cache_root() -> Option<std::path::PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join("Taix")
            .join("InstallerWebView"),
    )
}

/// 只接受 `<pid>-<nanos>` 形式的 `run_id`，防止路径逃逸。
#[cfg(target_os = "windows")]
fn valid_run_id(id: &str) -> bool {
    let Some((pid, nanos)) = id.split_once('-') else {
        return false;
    };
    !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && !nanos.is_empty()
        && nanos.bytes().all(|b| b.is_ascii_digit())
}

/// 为本次 GUI 运行创建唯一的临时 UDF，并一并返回传给清理进程的 `run_id`。
/// 形如 `%LOCALAPPDATA%\Taix\InstallerWebView\<pid>-<nanos>`，不同实例互不干扰。
#[cfg(target_os = "windows")]
pub(crate) fn create_webview_run_dir() -> Option<(std::path::PathBuf, String)> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let root = webview_cache_root()?;
    // 时钟早于 UNIX_EPOCH 时放弃，绝不回退到 0（会与 PID 复用一起造成目录重名）。
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let run_id = format!("{}-{nanos}", std::process::id());
    let dir = root.join(&run_id);
    std::fs::create_dir_all(&dir).ok()?;
    Some((dir, run_id))
}

/// GUI 启动时启动独立清理进程；父进程退出后立即删除本次运行的临时 UDF。
#[cfg(target_os = "windows")]
pub(crate) fn spawn_webview_cache_cleanup(run_id: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    let exe = std::env::current_exe()?;
    std::process::Command::new(exe)
        .arg(CLEANUP_ARG)
        .arg(std::process::id().to_string())
        .arg(run_id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

/// `--cleanup-webview-cache <parent_pid> <run_id>` 的实际执行体。
///
/// 只接受 `<pid>-<nanos>` 形式的 `run_id` 并拼回固定根目录，不接受任意路径；
/// 等父进程退出后删除本次运行唯一的 UDF，不会接触其它实例的数据。
#[cfg(target_os = "windows")]
pub(crate) fn run_webview_cache_cleanup(parent_pid: u32, run_id: &str) {
    use std::os::windows::fs::MetadataExt;
    // 本模块下有同名子模块 platform::windows，必须用 ::windows 指向外部 crate。
    use ::windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use ::windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    fn is_reparse(path: &std::path::Path) -> bool {
        std::fs::symlink_metadata(path).map_or(true, |m| {
            m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        })
    }

    if !valid_run_id(run_id) {
        return;
    }
    let Some(root) = webview_cache_root() else {
        return;
    };
    let dir = root.join(run_id);

    // SAFETY: 任意 u32 PID 都安全——OpenProcess 失败即放弃；只等待进程句柄，
    // 无限等待直到父进程退出；句柄只关闭一次。
    let exited = unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) else {
            return;
        };
        let wait = WaitForSingleObject(handle, u32::MAX); // INFINITE
        let _ = CloseHandle(handle);
        wait == WAIT_OBJECT_0
    };
    if !exited {
        return;
    }

    // fail-closed：元数据读取失败也按 reparse 处理并跳过，绝不递归删除可疑目录。
    if is_reparse(&dir) {
        return;
    }
    for _ in 0..DELETE_RETRIES {
        if !dir.exists() {
            return;
        }
        if std::fs::remove_dir_all(&dir).is_ok() {
            return;
        }
        std::thread::sleep(RETRY_DELAY);
    }
}

pub fn restore_backup(
    backup_dir: &std::path::Path,
    install_dir: &std::path::Path,
) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(backup_dir)? {
        let entry = entry?;
        let src = entry.path();
        let dst = install_dir.join(entry.file_name());
        std::fs::copy(&src, &dst)?;
    }
    Ok(())
}

/// 检测安装目录（优先使用记录文件，其次使用其他方式）
pub fn detect_install_dir() -> PathBuf {
    // 优先从安装路径记录文件读取
    if let Some(path) = read_install_location() {
        return path;
    }

    let default = <() as Platform>::default_install_dir();

    if default.join("taix-shell.exe").exists() {
        return default;
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            if dir.join("taix-shell.exe").exists() {
                return dir.to_path_buf();
            }
        }
    }

    let common_paths = [
        r"C:\Program Files\Taix",
        r"C:\Program Files (x86)\Taix",
        r"C:\Taix",
    ];

    for path in &common_paths {
        let p = PathBuf::from(path);
        if p.join("taix-shell.exe").exists() {
            return p;
        }
    }

    default
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::valid_run_id;

    #[test]
    fn run_id_accepts_pid_and_nanos() {
        assert!(valid_run_id("123-456"));
        assert!(valid_run_id("4294967295-18446744073709551615"));
    }

    #[test]
    fn run_id_rejects_path_traversal_and_malformed_ids() {
        for id in [
            "", "-456", "123-", "1-2-3", "../x-1", "1/2-3", "1a-2", "1-２", // 非 ASCII 数字
        ] {
            assert!(!valid_run_id(id), "should reject {id:?}");
        }
    }
}
