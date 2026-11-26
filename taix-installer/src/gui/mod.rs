use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

use anyhow::Result;
use image::GenericImageView;
use serde::Deserialize;
use tao::event::WindowEvent;
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;
use tao::window::Icon;
use tao::window::WindowBuilder;
#[cfg(target_os = "windows")]
use wry::WebContext;
use wry::WebViewBuilder;

use crate::i18n::I18n;
use crate::install::cleanup_legacy_dlls;
use crate::platform;
use crate::platform::restore_backup;
use crate::sfx;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const WINDOW_WIDTH: f64 = 660.0;
const WINDOW_HEIGHT: f64 = 480.0;

#[derive(Debug)]
enum InstEvent {
    Progress {
        step: u32,
        total: u32,
        message: String,
    },
    StatusText(String),
    Extracting,
    Complete(String),
    Error(String),
    StatusResponse {
        has_payload: bool,
        existing_install: Option<String>,
        default_dir: String,
    },
    DirSelected(Option<String>),
    Close,
    WorkerDone,
}

#[derive(Deserialize)]
struct IpcMessage {
    cmd: String,
    payload: Option<serde_json::Value>,
    #[serde(default)]
    lang: Option<String>,
}

fn frontend_html() -> &'static str {
    include_str!("../../frontend/index.html")
}

fn get_window_title() -> String {
    // 检测系统语言
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Globalization::GetUserDefaultUILanguage;
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        // LANG_CHINESE = 0x04 (primary language ID)
        let primary_lang = lang_id & 0x3FF;
        if primary_lang == 0x04 {
            return "Taix 安装程序".to_string();
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let lang = std::env::var("LANG")
            .or_else(|_| std::env::var("LC_ALL"))
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .unwrap_or_default();
        if lang.to_lowercase().starts_with("zh") {
            return "Taix 安装程序".to_string();
        }
    }

    "Taix Installer".to_string()
}

fn load_icon() -> Option<Icon> {
    let png_data = include_bytes!("../../resources/app_icon.png");
    let img = image::load_from_memory(png_data).ok()?;
    let (w, h) = img.dimensions();
    let rgba = img.to_rgba8().into_raw();
    Icon::from_rgba(rgba, w, h).ok()
}

/// GUI 子系统没有控制台，panic=abort 也不会展开；初始化失败必须显式告知用户。
fn show_fatal_and_exit(msg: &str, hwnd: isize) -> ! {
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd;

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

        // SAFETY: hwnd 由 WindowExtWindows::hwnd() 转成指针大小整数再转回，HSTRING 临时值
        // 的生命周期覆盖本次调用；MessageBoxW 只在调用期间使用这些参数。
        unsafe {
            let _ = MessageBoxW(
                Some(HWND(hwnd as *mut std::ffi::c_void)),
                &windows::core::HSTRING::from(msg),
                &windows::core::HSTRING::from("Taix 安装程序"),
                MB_ICONERROR | MB_OK,
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    eprintln!("{msg}");

    std::process::exit(1)
}

pub fn run_gui() {
    let event_loop: EventLoop<InstEvent> = EventLoopBuilder::<InstEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(get_window_title())
        .with_inner_size(tao::dpi::LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT))
        .with_resizable(false)
        .with_decorations(true)
        .with_window_icon(load_icon())
        .build(&event_loop)
        .unwrap_or_else(|e| show_fatal_and_exit(&format!("无法创建安装窗口：{e}"), 0));

    // 居中窗口（需要考虑 scale_factor）
    if let Some(monitor) = window.primary_monitor() {
        let monitor_size = monitor.size(); // Physical size
        let scale_factor = monitor.scale_factor();

        // 转换为 logical 尺寸
        let monitor_width_logical = monitor_size.width as f64 / scale_factor;
        let monitor_height_logical = monitor_size.height as f64 / scale_factor;

        // 计算居中位置
        let x = (monitor_width_logical - WINDOW_WIDTH) / 2.0;
        let y = (monitor_height_logical - WINDOW_HEIGHT) / 2.0;

        window.set_outer_position(tao::dpi::LogicalPosition::new(x, y));
    }

    #[cfg(target_os = "windows")]
    apply_window_style(&window);

    #[cfg(target_os = "windows")]
    let hwnd = window.hwnd() as isize;
    #[cfg(not(target_os = "windows"))]
    let hwnd = 0isize;

    let worker_running = Arc::new(AtomicBool::new(false));

    // WebView2 默认把用户数据文件夹建在 Setup.exe 同目录（*.WebView2\EBWebView）：
    // 只读目录会导致启动失败，且会在下载目录留下永不清理的残留。
    // 改为本次运行唯一的临时 UDF，并由独立进程在退出时删除，不留下持久缓存。
    #[cfg(target_os = "windows")]
    let mut web_context = {
        // 绝不能传 None：wry 会回退到默认 UDF，即 Setup.exe 旁边的 EBWebView。
        let Some(dir) = platform::create_webview_run_dir() else {
            show_fatal_and_exit("无法创建临时 WebView 数据目录，无法初始化 WebView。", hwnd)
        };
        let Some(run_id) = dir.file_name().and_then(|name| name.to_str()) else {
            show_fatal_and_exit("临时 WebView 数据目录名无效。", hwnd)
        };
        if let Err(e) = platform::spawn_webview_cache_cleanup(run_id) {
            show_fatal_and_exit(&format!("无法启动缓存清理进程：{e}"), hwnd);
        }
        WebContext::new(Some(dir))
    };

    // Windows 上 wry 在 build 时读取 data_directory；WebContext 无需比 WebView 活得久。
    // （wry 的保活警告针对 macOS 自定义协议，本程序不使用。）

    // wry 0.48 的 with_web_context 是关联构造函数，不是可链式调用的方法
    #[cfg(target_os = "windows")]
    let builder = WebViewBuilder::with_web_context(&mut web_context);
    #[cfg(not(target_os = "windows"))]
    let builder = WebViewBuilder::new();

    let webview = builder
        .with_background_color((247, 247, 250, 255))
        .with_html(frontend_html())
        .with_navigation_handler(|uri| {
            let url = uri.to_string();
            if url.starts_with("https://") || url.starts_with("http://") {
                #[cfg(target_os = "windows")]
                unsafe {
                    use windows::Win32::UI::Shell::ShellExecuteW;
                    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
                    let _ = ShellExecuteW(
                        None,
                        None,
                        &windows::core::HSTRING::from(&url),
                        None,
                        None,
                        SW_SHOW,
                    );
                }
                false
            } else {
                true
            }
        })
        .with_ipc_handler({
            let proxy = proxy.clone();
            let worker_running = worker_running.clone();
            let hwnd_ipc = hwnd;
            move |req| {
                let body = req.body();
                let parsed: IpcMessage = match serde_json::from_str(body) {
                    Ok(m) => m,
                    Err(_) => return,
                };
                handle_ipc(parsed, &proxy, &worker_running, hwnd_ipc);
            }
        })
        .build(&window)
        .unwrap_or_else(|e| {
            show_fatal_and_exit(
                &format!(
                    "无法初始化安装界面：{e}\n请确认 WebView2 Runtime 可用或数据目录未被占用。"
                ),
                hwnd,
            )
        });

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            tao::event::Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if worker_running.load(Ordering::SeqCst) {
                    let _ = webview.evaluate_script(
                        "window.onRustMessage(JSON.stringify({type:'confirm_close'}))",
                    );
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            tao::event::Event::WindowEvent {
                event: WindowEvent::Moved(_),
                ..
            } => {}
            tao::event::Event::UserEvent(evt) => match evt {
                InstEvent::Close => {
                    *control_flow = ControlFlow::Exit;
                }
                InstEvent::WorkerDone => {
                    worker_running.store(false, Ordering::SeqCst);
                }
                InstEvent::Progress {
                    step,
                    total,
                    message,
                } => {
                    let json = serde_json::json!({
                        "type": "progress",
                        "step": step,
                        "total": total,
                        "message": message
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
                InstEvent::StatusText(msg) => {
                    let json = serde_json::json!({
                        "type": "status_text",
                        "message": msg
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
                InstEvent::Extracting => {
                    let _ = webview.evaluate_script(
                        "window.onRustMessage(JSON.stringify({type:'extracting'}))",
                    );
                }
                InstEvent::Complete(msg) => {
                    let json = serde_json::json!({
                        "type": "complete",
                        "message": msg
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
                InstEvent::Error(msg) => {
                    let json = serde_json::json!({
                        "type": "error",
                        "message": msg
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
                InstEvent::StatusResponse {
                    has_payload,
                    existing_install,
                    default_dir,
                } => {
                    let json = serde_json::json!({
                        "type": "status",
                        "has_payload": has_payload,
                        "existing_install": existing_install,
                        "default_dir": default_dir
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
                InstEvent::DirSelected(path) => {
                    let json = serde_json::json!({
                        "type": "dir_selected",
                        "path": path
                    });
                    let _ = webview
                        .evaluate_script(&format!("window.onRustMessage({})", json.to_string()));
                }
            },
            _ => {}
        }
    });
}

fn handle_ipc(
    msg: IpcMessage,
    proxy: &EventLoopProxy<InstEvent>,
    worker_running: &Arc<AtomicBool>,
    hwnd: isize,
) {
    let lang = msg.lang.as_deref();

    match msg.cmd.as_str() {
        "get_status" => {
            let has_payload = sfx::has_payload();
            let existing_install =
                platform::read_install_location().map(|p| p.to_string_lossy().to_string());
            let default_dir = <() as platform::Platform>::default_install_dir()
                .to_string_lossy()
                .to_string();

            let _ = proxy.send_event(InstEvent::StatusResponse {
                has_payload,
                existing_install,
                default_dir,
            });
        }
        "install" | "update" | "uninstall" => {
            let dir = msg
                .payload
                .and_then(|p| p.get("dir").and_then(|v| v.as_str().map(String::from)));
            let cmd = msg.cmd.clone();
            let proxy = proxy.clone();
            let worker_running = worker_running.clone();
            let i18n_clone = I18n::new(lang);
            worker_running.store(true, Ordering::SeqCst);

            thread::spawn(move || {
                let result = match cmd.as_str() {
                    "install" => run_install_with_progress(dir, &proxy, &i18n_clone),
                    "update" => run_update_with_progress(dir, &proxy, &i18n_clone),
                    "uninstall" => run_uninstall_with_progress(dir, &proxy, &i18n_clone),
                    _ => Err(anyhow::anyhow!("Unknown operation")),
                };

                match result {
                    Ok(msg) => {
                        let _ = proxy.send_event(InstEvent::Complete(msg));
                    }
                    Err(e) => {
                        let _ = proxy.send_event(InstEvent::Error(format!("{}", e)));
                    }
                }
                let _ = proxy.send_event(InstEvent::WorkerDone);
            });
        }
        "browse_dir" => {
            let default = msg
                .payload
                .and_then(|p| p.get("default").and_then(|v| v.as_str().map(String::from)))
                .unwrap_or_default();

            let selected = browse_folder(&default, hwnd);
            let _ = proxy.send_event(InstEvent::DirSelected(selected));
        }
        "open_link" => {
            let url = msg
                .payload
                .and_then(|p| p.get("url").and_then(|v| v.as_str().map(String::from)))
                .unwrap_or_default();
            if !url.is_empty() {
                #[cfg(target_os = "windows")]
                unsafe {
                    use windows::Win32::UI::Shell::ShellExecuteW;
                    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
                    let _ = ShellExecuteW(
                        None,
                        None,
                        &windows::core::HSTRING::from(&url),
                        None,
                        None,
                        SW_SHOW,
                    );
                }
            }
        }
        "close" => {
            let _ = proxy.send_event(InstEvent::Close);
        }
        "force_close" => {
            let _ = proxy.send_event(InstEvent::Close);
        }
        _ => {}
    }
}

fn run_install_with_progress(
    dir: Option<String>,
    proxy: &EventLoopProxy<InstEvent>,
    i18n: &I18n,
) -> Result<String> {
    if !sfx::has_payload() {
        anyhow::bail!("{}", i18n.err_invalid_installer());
    }

    let dest = if let Some(ref d) = dir {
        std::path::PathBuf::from(d)
    } else {
        <() as platform::Platform>::default_install_dir()
    };

    fn progress(step: u32, total: u32, msg: &str, proxy: &EventLoopProxy<InstEvent>) {
        let _ = proxy.send_event(InstEvent::Progress {
            step,
            total,
            message: msg.to_string(),
        });
    }

    progress(1, 4, i18n.step_check_process(), proxy);
    // 先停看门狗，避免进程被自动重启
    <() as platform::Platform>::stop_scheduled_task(platform::TASK_NAME);

    for proc_name in platform::PROCESSES {
        if <() as platform::Platform>::is_process_running(proc_name) {
            <() as platform::Platform>::stop_process(proc_name)?;
        }
    }
    #[cfg(target_os = "windows")]
    platform::windows::stop_plugin_processes();

    std::thread::sleep(std::time::Duration::from_secs(2));
    for proc_name in platform::PROCESSES {
        let mut retries = 0;
        while <() as platform::Platform>::is_process_running(proc_name) && retries < 5 {
            <() as platform::Platform>::stop_process(proc_name)?;
            std::thread::sleep(std::time::Duration::from_secs(1));
            retries += 1;
        }
        if <() as platform::Platform>::is_process_running(proc_name) {
            return Err(anyhow::anyhow!(
                "{}",
                i18n.err_cannot_stop_process(proc_name)
            ));
        }
    }

    progress(2, 4, i18n.step_extract(), proxy);
    let _ = proxy.send_event(InstEvent::Extracting);
    sfx::extract_to(&dest)?;
    let _ = cleanup_legacy_dlls(&dest);

    progress(3, 4, i18n.step_shortcut(), proxy);
    let client_exe = dest.join("Taix.exe");
    let start_menu_dir = <() as platform::Platform>::start_menu_dir();
    let start_menu_sc = start_menu_dir.join("Taix.lnk");
    if client_exe.exists() {
        <() as platform::Platform>::create_shortcut(&client_exe, &start_menu_sc, "Taix")?;
    }

    progress(4, 4, i18n.step_register_startup(), proxy);
    let shell_exe = dest.join("taix-shell.exe");
    if shell_exe.exists() {
        <() as platform::Platform>::register_startup(&shell_exe, platform::TASK_NAME)?;
    }
    if shell_exe.exists() {
        let _ = <() as platform::Platform>::start_process(&shell_exe);
    }

    platform::save_install_location(&dest)?;

    Ok(i18n.complete_install(&dest.display().to_string()))
}

fn run_update_with_progress(
    dir: Option<String>,
    proxy: &EventLoopProxy<InstEvent>,
    i18n: &I18n,
) -> Result<String> {
    if !sfx::has_payload() {
        anyhow::bail!("{}", i18n.err_invalid_installer());
    }

    let install_dir = if let Some(ref d) = dir {
        std::path::PathBuf::from(d)
    } else {
        platform::detect_install_dir()
    };

    if !install_dir.exists() {
        anyhow::bail!("{}", i18n.err_no_install());
    }

    fn progress(step: u32, total: u32, msg: &str, proxy: &EventLoopProxy<InstEvent>) {
        let _ = proxy.send_event(InstEvent::Progress {
            step,
            total,
            message: msg.to_string(),
        });
    }

    progress(1, 5, i18n.step_stop_process(), proxy);
    // 先停看门狗，避免进程被自动重启
    <() as platform::Platform>::stop_scheduled_task(platform::TASK_NAME);

    for proc_name in platform::PROCESSES {
        if <() as platform::Platform>::is_process_running(proc_name) {
            <() as platform::Platform>::stop_process(proc_name)?;
        }
    }
    #[cfg(target_os = "windows")]
    platform::windows::stop_plugin_processes();
    std::thread::sleep(std::time::Duration::from_secs(2));
    for proc_name in platform::PROCESSES {
        let mut retries = 0;
        while <() as platform::Platform>::is_process_running(proc_name) && retries < 5 {
            <() as platform::Platform>::stop_process(proc_name)?;
            std::thread::sleep(std::time::Duration::from_secs(1));
            retries += 1;
        }
        if <() as platform::Platform>::is_process_running(proc_name) {
            return Err(anyhow::anyhow!(
                "{}",
                i18n.err_cannot_stop_process(proc_name)
            ));
        }
    }

    progress(2, 5, i18n.step_backup(), proxy);
    let backup_dir = install_dir.with_extension("bak");
    if backup_dir.exists() {
        let _ = std::fs::remove_dir_all(&backup_dir);
    }
    let critical_files = [
        "Taix.exe",
        "taix-shell.exe",
        "taix-server.exe",
        "taix-monitor-windows.exe",
    ];
    std::fs::create_dir_all(&backup_dir)?;
    for file in &critical_files {
        let src = install_dir.join(file);
        if src.exists() {
            let dst = backup_dir.join(file);
            std::fs::copy(&src, &dst)?;
        }
    }

    progress(3, 5, i18n.step_extract_update(), proxy);
    let _ = proxy.send_event(InstEvent::Extracting);
    sfx::extract_to(&install_dir)?;
    let _ = cleanup_legacy_dlls(&install_dir);

    progress(4, 5, i18n.step_verify(), proxy);
    let critical_files = [
        "Taix.exe",
        "taix-shell.exe",
        "taix-server.exe",
        "taix-monitor-windows.exe",
    ];
    for file in &critical_files {
        if !install_dir.join(file).exists() {
            let _ = proxy.send_event(InstEvent::StatusText(i18n.msg_restore_backup().to_string()));
            restore_backup(&backup_dir, &install_dir)?;
            anyhow::bail!("{}", i18n.err_missing_file(file));
        }
    }

    progress(5, 5, i18n.step_restart(), proxy);
    let shell_exe = install_dir.join("taix-shell.exe");
    <() as platform::Platform>::register_startup(&shell_exe, platform::TASK_NAME)?;
    let _ = <() as platform::Platform>::start_process(&shell_exe);

    std::thread::sleep(std::time::Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&backup_dir);
    platform::save_install_location(&install_dir)?;

    Ok(i18n.complete_update(&install_dir.display().to_string()))
}

fn run_uninstall_with_progress(
    dir: Option<String>,
    proxy: &EventLoopProxy<InstEvent>,
    i18n: &I18n,
) -> Result<String> {
    let install_dir = if let Some(ref d) = dir {
        std::path::PathBuf::from(d)
    } else {
        platform::detect_install_dir()
    };

    if !install_dir.exists() {
        anyhow::bail!("{}", i18n.err_install_dir_not_exist());
    }

    fn progress(step: u32, total: u32, msg: &str, proxy: &EventLoopProxy<InstEvent>) {
        let _ = proxy.send_event(InstEvent::Progress {
            step,
            total,
            message: msg.to_string(),
        });
    }

    progress(1, 4, i18n.step_stop_process(), proxy);
    for proc_name in platform::PROCESSES {
        let _ = <() as platform::Platform>::stop_process(proc_name);
    }
    #[cfg(target_os = "windows")]
    platform::windows::stop_plugin_processes();
    std::thread::sleep(std::time::Duration::from_secs(1));

    progress(2, 4, i18n.step_remove_shortcut(), proxy);
    let start_menu_sc = <() as platform::Platform>::start_menu_dir().join("Taix.lnk");
    let desktop_sc = <() as platform::Platform>::desktop_dir().join("Taix.lnk");
    let _ = <() as platform::Platform>::remove_shortcut(&start_menu_sc);
    let _ = <() as platform::Platform>::remove_shortcut(&desktop_sc);

    progress(3, 4, i18n.step_unregister(), proxy);
    let _ = <() as platform::Platform>::unregister_startup(platform::TASK_NAME);

    #[cfg(target_os = "windows")]
    {
        let reg_path = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let old_keys = ["Taix", "TaixServer", "TaixMonitor", "TaixShell"];
        for key in &old_keys {
            let _ = std::process::Command::new("reg")
                .args(["delete", &format!("HKCU\\{}", reg_path), "/v", key, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        let legacy_tasks = ["TaixMonitor", "TaixServer"];
        for task in &legacy_tasks {
            let _ = std::process::Command::new("schtasks")
                .args(["/DELETE", "/F", "/TN", task])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // 插件系统写入的通知身份（共享 AUMID + 每个插件一份）
        platform::windows::remove_plugin_notification_identity();
    }

    progress(4, 4, i18n.step_delete_files(), proxy);
    let exe_files = [
        "Taix.exe",
        "taix-shell.exe",
        "taix-server.exe",
        "taix-monitor-windows.exe",
    ];
    for exe in &exe_files {
        let path = install_dir.join(exe);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }
    let resources_dir = install_dir.join("resources");
    if resources_dir.exists() {
        let _ = std::fs::remove_dir_all(&resources_dir);
    }

    platform::remove_install_location()?;

    Ok(i18n.complete_uninstall().to_string())
}

fn browse_folder(default: &str, hwnd: isize) -> Option<String> {
    #[allow(non_snake_case)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            IFileDialog, IShellItem, SHCreateItemFromParsingName, FOS_PATHMUSTEXIST,
            FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        };

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let dialog: IFileDialog = CoCreateInstance(
            &windows::Win32::UI::Shell::FileOpenDialog,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .ok()?;

        dialog
            .SetOptions(FOS_PICKFOLDERS | FOS_PATHMUSTEXIST)
            .ok()?;

        if !default.is_empty() {
            if let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(default), None)
            {
                let _ = dialog.SetFolder(&item);
            }
        }

        dialog.SetTitle(&HSTRING::from("选择 Taix 安装目录")).ok()?;

        let parent = HWND(hwnd as *mut std::ffi::c_void);
        dialog.Show(Some(parent)).ok()?;

        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(path.to_string().ok()?)
    }
}

#[cfg(target_os = "windows")]
fn apply_window_style(window: &tao::window::Window) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};

    let hwnd = window.hwnd() as *mut std::ffi::c_void;
    let hwnd = windows::Win32::Foundation::HWND(hwnd);

    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20) = 0 → light theme
        let light: i32 = 0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            &light as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );

        // DWMWA_WINDOW_CORNER_PREFERENCE (33) → DWMWCP_ROUND (2)
        let corner_pref: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(33),
            &corner_pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}
