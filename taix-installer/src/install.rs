use anyhow::{bail, Result};
use std::path::PathBuf;

use crate::platform::{remove_install_location, save_install_location, Platform, TASK_NAME};
use crate::sfx;
use crate::ui::cli;

pub fn run_install(
    install_dir: Option<PathBuf>,
    _silent: bool,
    _desktop_shortcut: bool,
    _defender_exclusion: bool,
) -> Result<()> {
    if !sfx::has_payload() {
        bail!("安装程序无效");
    }

    let dest = if let Some(dir) = install_dir {
        dir
    } else {
        let default = <() as Platform>::default_install_dir();
        cli::prompt_install_dir(&default)?
    };

    cli::show_step(1, 4, "检查运行中的进程...");
    crate::platform::stop_running_processes().map_err(|proc_name| {
        anyhow::anyhow!("无法停止进程: {}\n请手动关闭后重试", proc_name)
    })?;

    cli::show_step(2, 4, "解压文件...");
    cli::show_extracting();
    sfx::extract_to(&dest, "安装程序无效")?;

    if let Err(e) = cleanup_legacy_dlls(&dest) {
        println!("[警告] 清理旧版动态库失败: {e}");
    }

    cli::show_step(3, 4, "创建快捷方式...");
    let client_exe = dest.join("Taix.exe");
    let start_menu_dir = <() as Platform>::start_menu_dir();
    let start_menu_sc = start_menu_dir.join("Taix.lnk");

    if client_exe.exists() {
        <() as Platform>::create_shortcut(&client_exe, &start_menu_sc, "Taix")?;
    }

    cli::show_step(4, 4, "注册开机启动...");
    let shell_exe = dest.join("taix-shell.exe");
    if shell_exe.exists() {
        <() as Platform>::register_startup(&shell_exe, TASK_NAME)?;
    }

    // 启动 taix-shell
    if shell_exe.exists() {
        let _ = <() as Platform>::start_process(&shell_exe);
    }

    save_install_location(&dest)?;

    cli::show_complete("安装完成!");
    println!("安装目录: {}", dest.display());
    cli::wait_exit();

    Ok(())
}

pub fn run_uninstall(install_dir: Option<PathBuf>, _silent: bool) -> Result<()> {
    let install_dir = if let Some(dir) = install_dir {
        dir
    } else {
        crate::platform::detect_install_dir()
    };

    if !install_dir.exists() {
        bail!("Taix 安装目录不存在");
    }

    cli::show_step(1, 4, "停止运行中的进程...");
    crate::platform::stop_running_processes().map_err(|proc_name| {
        anyhow::anyhow!("无法停止进程: {}\n请手动关闭后重试", proc_name)
    })?;

    cli::show_step(2, 4, "删除快捷方式...");
    let start_menu_sc = <() as Platform>::start_menu_dir().join("Taix.lnk");
    let desktop_sc = <() as Platform>::desktop_dir().join("Taix.lnk");
    let _ = <() as Platform>::remove_shortcut(&start_menu_sc);
    let _ = <() as Platform>::remove_shortcut(&desktop_sc);

    cli::show_step(3, 4, "注销开机启动...");
    let _ = <() as Platform>::unregister_startup(TASK_NAME);

    // 清理旧版注册表项
    #[cfg(target_os = "windows")]
    {
        let reg_path = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let old_keys = ["Taix", "TaixServer", "TaixMonitor", "TaixShell"];
        for key in old_keys {
            let _ = std::process::Command::new("reg")
                .args(["delete", &format!("HKCU\\{}", reg_path), "/v", key, "/f"])
                .output();
        }

        let legacy_tasks = ["TaixMonitor", "TaixServer"];
        for task in legacy_tasks {
            let _ = std::process::Command::new("schtasks")
                .args(["/DELETE", "/F", "/TN", task])
                .output();
        }

        // 插件系统写入的通知身份（共享 AUMID + 每个插件一份）
        crate::platform::windows::remove_plugin_notification_identity();
    }

    cli::show_step(4, 4, "删除程序文件...");
    let exe_files = [
        "Taix.exe",
        "taix-shell.exe",
        "taix-server.exe",
        "taix-monitor-windows.exe",
        "libSkiaSharp.dll",
        "libHarfBuzzSharp.dll",
        "av_libglesv2.dll",
    ];

    for exe in exe_files {
        let path = install_dir.join(exe);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }

    let resources_dir = install_dir.join("resources");
    if resources_dir.exists() {
        let _ = std::fs::remove_dir_all(&resources_dir);
    }
    cleanup_install_dirs(&install_dir).map_err(|e| anyhow::anyhow!("{}", e))?;

    remove_install_location()?;

    cli::show_complete("卸载完成!");
    println!("注意: 用户数据已保留");
    cli::wait_exit();

    Ok(())
}

/// 清理随程序安装的插件与 webui 目录；用户数据（Data/ 等）保留。
/// 删除失败向上返回明确原因，不能静默把“还留着旧插件”当成卸载成功。
pub fn cleanup_install_dirs(install_dir: &std::path::Path) -> Result<(), String> {
    for dir in ["plugins", "webui"] {
        let path = install_dir.join(dir);
        if path.exists() {
            std::fs::remove_dir_all(&path)
                .map_err(|e| format!("删除 {} 失败: {}", path.display(), e))?;
        }
    }
    let marker = install_dir.join(".taix-installer-plugins");
    if marker.exists() {
        std::fs::remove_file(&marker)
            .map_err(|e| format!("删除 {} 失败: {}", marker.display(), e))?;
    }
    Ok(())
}

/// 删除旧版遗留的动态库文件
pub fn cleanup_legacy_dlls(dest: &std::path::Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        let legacy_dlls = [
            "libSkiaSharp.dll",
            "libHarfBuzzSharp.dll",
            "av_libglesv2.dll",
        ];
        for dll in legacy_dlls {
            let path = dest.join(dll);
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| anyhow::anyhow!("删除 {} 失败: {}", path.display(), e))?;
            }
        }
    }
    Ok(())
}
