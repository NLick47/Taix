//! 安装器自建的中英文文案（不使用 windui 的 i18n feature）。

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Install,
    Update,
    Uninstall,
}

#[derive(Clone, Copy)]
pub struct I18n {
    lang: Lang,
}

impl I18n {
    /// 跟随系统界面语言：中文（含简繁）→ 中文，其余 → 英文。
    pub fn detect() -> Self {
        Self {
            lang: detect_lang(),
        }
    }

    /// 显式指定语言（`zh` / `en`；无法识别时按中文处理，None 时跟随系统）。
    #[cfg(test)]
    pub fn new(lang: Option<&str>) -> Self {
        let lang = match lang {
            Some(s) if s.to_ascii_lowercase().starts_with("en") => Lang::En,
            Some(_) => Lang::Zh,
            None => detect_lang(),
        };
        Self { lang }
    }

    fn zh(self) -> bool {
        matches!(self.lang, Lang::Zh)
    }

    // ---- 图形界面文案 ----

    pub fn window_title(self) -> &'static str {
        if self.zh() {
            "Taix 安装程序"
        } else {
            "Taix Installer"
        }
    }

    pub fn brand_desc(self) -> &'static str {
        if self.zh() {
            "统计应用/网站使用时长"
        } else {
            "Track app/website usage time"
        }
    }

    pub fn path_label(self) -> &'static str {
        if self.zh() {
            "安装位置"
        } else {
            "INSTALL LOCATION"
        }
    }

    pub fn browse(self) -> &'static str {
        if self.zh() {
            "浏览文件夹"
        } else {
            "Browse folder"
        }
    }

    pub fn browse_title(self) -> &'static str {
        if self.zh() {
            "选择 Taix 安装目录"
        } else {
            "Select Taix installation folder"
        }
    }

    pub fn action_install(self) -> &'static str {
        if self.zh() {
            "安装"
        } else {
            "Install"
        }
    }

    pub fn action_update(self) -> &'static str {
        if self.zh() {
            "更新"
        } else {
            "Update"
        }
    }

    pub fn action_uninstall(self) -> &'static str {
        if self.zh() {
            "卸载"
        } else {
            "Uninstall"
        }
    }

    pub fn action_finish(self) -> &'static str {
        if self.zh() {
            "完成"
        } else {
            "Finish"
        }
    }

    pub fn action_retry(self) -> &'static str {
        if self.zh() {
            "重试"
        } else {
            "Retry"
        }
    }

    pub fn action_label(self, action: Action) -> &'static str {
        match action {
            Action::Install => self.action_install(),
            Action::Update => self.action_update(),
            Action::Uninstall => self.action_uninstall(),
        }
    }

    pub fn status_invalid(self) -> &'static str {
        if self.zh() {
            "安装程序无效，请重新下载"
        } else {
            "Installer is invalid, please re-download"
        }
    }

    pub fn status_installed(self, path: &str) -> String {
        if self.zh() {
            format!("已安装 — {path}")
        } else {
            format!("Installed — {path}")
        }
    }

    pub fn status_ready_install(self) -> &'static str {
        if self.zh() {
            "准备安装"
        } else {
            "Ready to install"
        }
    }

    pub fn status_done(self, action: Action) -> &'static str {
        match (self.zh(), action) {
            (true, Action::Install) => "安装完成",
            (true, Action::Update) => "更新完成",
            (true, Action::Uninstall) => "卸载完成",
            (false, Action::Install) => "Installed",
            (false, Action::Update) => "Updated",
            (false, Action::Uninstall) => "Uninstalled",
        }
    }

    pub fn progress_title(self, action: Action) -> &'static str {
        match (self.zh(), action) {
            (true, Action::Install) => "正在安装...",
            (true, Action::Update) => "正在更新...",
            (true, Action::Uninstall) => "正在卸载...",
            (false, Action::Install) => "Installing...",
            (false, Action::Update) => "Updating...",
            (false, Action::Uninstall) => "Uninstalling...",
        }
    }

    pub fn step_counter(self, step: u32, total: u32) -> String {
        if self.zh() {
            format!("步骤 {step}/{total}")
        } else {
            format!("Step {step}/{total}")
        }
    }

    pub fn progress_extracting(self) -> &'static str {
        if self.zh() {
            "正在解压..."
        } else {
            "Extracting..."
        }
    }

    pub fn complete_title(self, action: Action) -> &'static str {
        match (self.zh(), action) {
            (true, Action::Install) => "安装完成！",
            (true, Action::Update) => "更新完成！",
            (true, Action::Uninstall) => "卸载完成！",
            (false, Action::Install) => "Installation complete!",
            (false, Action::Update) => "Update complete!",
            (false, Action::Uninstall) => "Uninstall complete!",
        }
    }

    pub fn complete_install(self, dir: &str) -> String {
        if self.zh() {
            format!("Taix 已成功安装到您的计算机。\n安装目录: {dir}")
        } else {
            format!("Taix has been successfully installed.\nInstall location: {dir}")
        }
    }

    pub fn complete_update(self, dir: &str) -> String {
        if self.zh() {
            format!("Taix 已成功更新。\n安装目录: {dir}")
        } else {
            format!("Taix has been successfully updated.\nInstall location: {dir}")
        }
    }

    pub fn complete_uninstall(self) -> &'static str {
        if self.zh() {
            "注意: 用户数据已保留"
        } else {
            "Note: User data has been preserved"
        }
    }

    pub fn error_title(self) -> &'static str {
        if self.zh() {
            "操作失败"
        } else {
            "Operation failed"
        }
    }

    pub fn confirm_close_title(self) -> &'static str {
        if self.zh() {
            "确认退出"
        } else {
            "Confirm exit"
        }
    }

    pub fn confirm_close_msg(self) -> &'static str {
        if self.zh() {
            "操作正在运行中，确定要关闭窗口吗？"
        } else {
            "An operation is running. Are you sure you want to close?"
        }
    }

    pub fn cancel(self) -> &'static str {
        if self.zh() {
            "取消"
        } else {
            "Cancel"
        }
    }

    pub fn confirm_exit(self) -> &'static str {
        if self.zh() {
            "退出"
        } else {
            "Quit"
        }
    }

    pub fn close(self) -> &'static str {
        if self.zh() {
            "关闭"
        } else {
            "Close"
        }
    }

    pub fn license_title(self) -> &'static str {
        "MIT License"
    }

    // ---- 后台步骤 / 结果消息 ----

    pub fn step_check_process(self) -> &'static str {
        if self.zh() {
            "检查运行中的进程..."
        } else {
            "Checking running processes..."
        }
    }

    pub fn step_extract(self) -> &'static str {
        if self.zh() {
            "解压文件..."
        } else {
            "Extracting files..."
        }
    }

    pub fn step_shortcut(self) -> &'static str {
        if self.zh() {
            "创建快捷方式..."
        } else {
            "Creating shortcuts..."
        }
    }

    pub fn step_register_startup(self) -> &'static str {
        if self.zh() {
            "注册开机启动..."
        } else {
            "Registering startup..."
        }
    }

    pub fn step_stop_process(self) -> &'static str {
        if self.zh() {
            "停止运行中的进程..."
        } else {
            "Stopping running processes..."
        }
    }

    pub fn step_backup(self) -> &'static str {
        if self.zh() {
            "备份当前版本..."
        } else {
            "Backing up current version..."
        }
    }

    pub fn step_extract_update(self) -> &'static str {
        if self.zh() {
            "解压更新文件..."
        } else {
            "Extracting update files..."
        }
    }

    pub fn step_verify(self) -> &'static str {
        if self.zh() {
            "验证安装..."
        } else {
            "Verifying installation..."
        }
    }

    pub fn step_restart(self) -> &'static str {
        if self.zh() {
            "重启服务..."
        } else {
            "Restarting services..."
        }
    }

    pub fn step_remove_shortcut(self) -> &'static str {
        if self.zh() {
            "删除快捷方式..."
        } else {
            "Removing shortcuts..."
        }
    }

    pub fn step_unregister(self) -> &'static str {
        if self.zh() {
            "注销开机启动..."
        } else {
            "Unregistering startup..."
        }
    }

    pub fn step_delete_files(self) -> &'static str {
        if self.zh() {
            "删除程序文件..."
        } else {
            "Deleting program files..."
        }
    }

    pub fn err_invalid_installer(self) -> &'static str {
        if self.zh() {
            "安装程序无效"
        } else {
            "Installer is invalid"
        }
    }

    pub fn err_cannot_stop_process(self, proc_name: &str) -> String {
        if self.zh() {
            format!("无法停止进程: {proc_name}\n请手动关闭后重试")
        } else {
            format!("Cannot stop process: {proc_name}\nPlease close it manually and retry")
        }
    }

    pub fn err_cleanup_install_dirs(self, detail: &str) -> String {
        if self.zh() {
            format!("清理插件或界面文件失败: {detail}\n请关闭占用程序后重试")
        } else {
            format!("Failed to remove plugin or web UI files: {detail}\nPlease close programs using them and retry")
        }
    }

    pub fn err_missing_file(self, file: &str) -> String {
        if self.zh() {
            format!("缺少核心文件: {file}")
        } else {
            format!("Missing core file: {file}")
        }
    }

    pub fn err_no_install(self) -> &'static str {
        if self.zh() {
            "未找到 Taix 安装"
        } else {
            "Taix installation not found"
        }
    }

    pub fn err_install_dir_not_exist(self) -> &'static str {
        if self.zh() {
            "Taix 安装目录不存在"
        } else {
            "Taix installation directory does not exist"
        }
    }

    pub fn msg_restore_backup(self) -> &'static str {
        if self.zh() {
            "更新失败，正在恢复备份..."
        } else {
            "Update failed, restoring backup..."
        }
    }
}

#[cfg(target_os = "windows")]
fn detect_lang() -> Lang {
    // 直接声明所需的单个 Win32 符号，避免为一行语言探测引入整套 windows crate。
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }

    // SAFETY: GetUserDefaultUILanguage 无参数、无副作用，可在任意线程调用。
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    // LANGID 低 10 位为主语言 ID；0x04 = LANG_CHINESE（含简繁）。
    if lang_id & 0x3FF == 0x04 {
        Lang::Zh
    } else {
        Lang::En
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_lang() -> Lang {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            if !val.is_empty() {
                return if val.to_ascii_lowercase().starts_with("zh") {
                    Lang::Zh
                } else {
                    Lang::En
                };
            }
        }
    }
    Lang::En
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_all_core_strings() {
        for i in [I18n::new(Some("zh")), I18n::new(Some("en"))] {
            assert!(!i.window_title().is_empty());
            assert!(!i.action_label(Action::Install).is_empty());
            assert!(!i.progress_title(Action::Update).is_empty());
            assert!(!i.complete_title(Action::Uninstall).is_empty());
            assert!(i.err_cleanup_install_dirs("locked").contains("locked"));
            assert!(i.complete_install("C:\\Taix").contains("C:\\Taix"));
            assert!(i.status_installed("C:\\Taix").contains("C:\\Taix"));
        }
    }
}
