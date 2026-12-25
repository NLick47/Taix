use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetShellWindow, GetWindowLongPtrW, IsWindow, KillTimer, LoadImageW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW, CW_USEDEFAULT,
    GWLP_USERDATA, HICON, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, MF_SEPARATOR, MF_STRING,
    MSG, MSGFLT_ALLOW, TPM_LEFTBUTTON, TPM_NONOTIFY, TPM_RETURNCMD, WM_APP, WM_DESTROY,
    WM_LBUTTONDOWN, WM_NCCREATE, WM_NULL, WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_OVERLAPPED,
};

use crate::config::TrayConfig;
use crate::i18n::{menu_texts, MenuTexts};
use crate::platform::TrayCmd;
use crate::shutdown::Shutdown;

const WM_TRAYICON: u32 = WM_USER + 1;
const WM_APP_SHUTDOWN: u32 = WM_APP + 1;
const ID_TRAYICON: u32 = 1;
const TRAY_RETRY_TIMER_ID: usize = 0x5458;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayAction {
    Show,
    Exit,
}

impl TrayAction {
    const SHOW: u32 = 1001;
    const EXIT: u32 = 1002;

    const ALL: [Self; 2] = [Self::Show, Self::Exit];

    fn id(self) -> u32 {
        match self {
            Self::Show => Self::SHOW,
            Self::Exit => Self::EXIT,
        }
    }

    fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    fn label(self, texts: &MenuTexts) -> &'static str {
        match self {
            Self::Show => texts.show,
            Self::Exit => texts.quit,
        }
    }
}

fn dispatch(action: TrayAction, data: &TrayUserData) {
    tracing::info!(target: "taix_shell::tray", "dispatching tray action {:?}", action);
    match action {
        TrayAction::Show => {
            if data.cmd_tx.try_send(TrayCmd::LaunchClient).is_err() {
                tracing::warn!(target: "taix_shell::tray", "client launch queue full, dropping request");
            } else {
                tracing::debug!(target: "taix_shell::tray", "LaunchClient handed to the action thread");
            }
        }
        TrayAction::Exit => {
            tracing::info!(target: "taix_shell::tray", "exit requested from the tray menu");
            data.shutdown.request();
        }
    }
}

/// 存储于 GWLP_USERDATA 的托盘数据
struct TrayUserData {
    cmd_tx: std::sync::mpsc::SyncSender<TrayCmd>,
    icon: HICON,
    shutdown: Shutdown,
    texts: &'static MenuTexts,
    registered: std::cell::Cell<bool>,
    retry_attempt: std::cell::Cell<u32>,
}

impl TrayUserData {
    unsafe fn from_userdata(hwnd: HWND) -> Option<&'static Self> {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if ptr == 0 { None } else { Some(&*(ptr as *const Self)) }
    }
}

/// 延迟获取 TaskbarCreated 已注册消息 ID
fn taskbar_restart_msg() -> u32 {
    use std::sync::OnceLock;
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    *MSG_ID.get_or_init(|| unsafe {
        let name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        RegisterWindowMessageW(PCWSTR::from_raw(name.as_ptr()))
    })
}

unsafe fn show_context_menu(hwnd: HWND, texts: &MenuTexts) -> Option<TrayAction> {
    let menu = match CreatePopupMenu() {
        Ok(menu) => menu,
        Err(e) => {
            tracing::error!(target: "taix_shell::tray", "CreatePopupMenu failed: {}", e);
            return None;
        }
    };

    for (index, action) in TrayAction::ALL.into_iter().enumerate() {
        if index > 0 {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        }

        let label = wide(action.label(texts));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            action.id() as usize,
            PCWSTR::from_raw(label.as_ptr()),
        );
        tracing::debug!(
            target: "taix_shell::tray",
            "menu item added id={} action={:?} label={:?}",
            action.id(), action, action.label(texts)
        );
    }

    let mut point = POINT::default();
    let _ = GetCursorPos(&mut point);
    tracing::debug!(target: "taix_shell::tray", "popping up context menu at ({}, {})", point.x, point.y);

    let _ = SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        menu,
        TPM_LEFTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
        point.x,
        point.y,
        Some(0),
        hwnd,
        None,
    )
    .0 as u32;

    // 这一行是验证「菜单选择不再被 TPM_NONOTIFY 吞掉」的关键证据：id 应当等于
    // 被点中那一项的 ID，而不是恒为 0。
    tracing::info!(
        target: "taix_shell::tray",
        "TrackPopupMenu returned id={} → {:?}",
        selected, TrayAction::from_id(selected)
    );

    let _ = DestroyMenu(menu);
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));

    TrayAction::from_id(selected)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_SHUTDOWN => {
            tracing::info!(
                target: "taix_shell::tray",
                "WM_APP_SHUTDOWN received; destroying the tray window"
            );
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let userdata = cs.lpCreateParams;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, userdata as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_DESTROY => {
            tracing::info!(
                target: "taix_shell::tray",
                "WM_DESTROY received; removing tray icon and releasing TrayUserData"
            );
            let _ = KillTimer(Some(hwnd), TRAY_RETRY_TIMER_ID);
            // 先断开 GWLP_USERDATA 再释放：DestroyWindow 之后系统还会补送一个
            // WM_NCDESTROY，窗口过程那时会再读一次 USERDATA。若不清零，
            // TrayUserData::from_userdata 就会基于已释放的内存造出一个引用
            // —— 即使不解引用也是 UB。
            let userdata = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayUserData;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !userdata.is_null() {
                // 移除托盘图标
                if (*userdata).registered.get() {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = ID_TRAYICON;
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                // 销毁图标
                let _ = DestroyIcon((*userdata).icon);
                drop(Box::from_raw(userdata));
            }
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }

    let Some(data) = TrayUserData::from_userdata(hwnd) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    if msg == WM_TIMER && wparam.0 == TRAY_RETRY_TIMER_ID {
        let attempt = data.retry_attempt.get().saturating_add(1);
        data.retry_attempt.set(attempt);
        register_or_schedule(hwnd, data, attempt);
        return LRESULT(0);
    }

    // 托盘图标回调：左键直接唤起客户端，右键弹菜单
    if msg == WM_TRAYICON {
        match lparam.0 as u32 {
            WM_LBUTTONDOWN => {
                tracing::debug!(target: "taix_shell::tray", "tray icon left-click");
                dispatch(TrayAction::Show, data);
            }
            WM_RBUTTONUP => {
                tracing::debug!(target: "taix_shell::tray", "tray icon right-click; opening context menu");
                match show_context_menu(hwnd, data.texts) {
                    Some(action) => dispatch(action, data),
                    None => tracing::debug!(
                        target: "taix_shell::tray",
                        "context menu dismissed without a selection (id=0)"
                    ),
                }
            }
            other => tracing::trace!(
                target: "taix_shell::tray",
                "unhandled tray icon notification lparam={}",
                other
            ),
        }
        return LRESULT(0);
    }

    // explorer 重启后重新注册图标
    let restart_msg = taskbar_restart_msg();
    if restart_msg != 0 && msg == restart_msg {
        tracing::warn!(
            target: "taix_shell::tray",
            "TaskbarCreated received (explorer restarted); re-registering tray icon"
        );
        data.registered.set(false);
        data.retry_attempt.set(0);
        register_or_schedule(hwnd, data, 1);
        return LRESULT(0);
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run_tray(
    cmd_tx: std::sync::mpsc::SyncSender<TrayCmd>,
    config: TrayConfig,
    shutdown: Shutdown,
) -> anyhow::Result<()> {
    tracing::info!(
        target: "taix_shell::tray",
        "run_tray start theme={:?} language={:?} is_visible={}",
        config.theme, config.language, config.is_visible
    );

    if !config.is_visible {
        tracing::info!(
            target: "taix_shell::tray",
            "IsEnableTray=false: no tray icon; process keeps supervising server/monitor until shutdown"
        );
        shutdown.wait();
        return Ok(());
    }

    // 菜单主题是进程级设置，且必须在任何菜单创建之前应用。
    super::apply_menu_theme(config.theme);

    let icon = match load_icon() {
        Ok(icon) => icon,
        Err(e) => {
            tracing::error!(target: "taix_shell::tray", "failed to load tray icon: {:#}", e);
            return Err(e);
        }
    };
    tracing::debug!(target: "taix_shell::tray", "tray icon loaded");

    if !shutdown.wait_for(Duration::from_secs(1)) {
        tracing::info!(
            target: "taix_shell::tray",
            "shutdown during taskbar readiness wait; aborting tray startup"
        );
        return Ok(());
    }

    let shell_window = unsafe { GetShellWindow() };
    let shell_window_valid = unsafe { IsWindow(Some(shell_window)).as_bool() };
    tracing::info!(
        target: "taix_shell::tray",
        "tray environment shell_window={:?} valid={} pid={}",
        shell_window,
        shell_window_valid,
        std::process::id()
    );

    let userdata = Box::new(TrayUserData {
        cmd_tx,
        icon,
        shutdown: shutdown.clone(),
        texts: menu_texts(config.language),
        registered: std::cell::Cell::new(false),
        retry_attempt: std::cell::Cell::new(0),
    });
    let userdata_ptr = Box::into_raw(userdata);

    let hwnd = match create_hidden_window(userdata_ptr as *mut std::ffi::c_void) {
        Ok(hwnd) => hwnd,
        Err(e) => {
            tracing::error!(target: "taix_shell::tray", "CreateWindowExW failed: {:#}", e);
            let data = unsafe { Box::from_raw(userdata_ptr) };
            let _ = unsafe { DestroyIcon(data.icon) };
            drop(data);
            return Err(e);
        }
    };
    tracing::info!(target: "taix_shell::tray", "hidden tray window created hwnd={:?}", hwnd);

    let restart_msg = taskbar_restart_msg();
    if restart_msg != 0 {
        if let Err(e) =
            unsafe { ChangeWindowMessageFilterEx(hwnd, restart_msg, MSGFLT_ALLOW, None) }
        {
            tracing::warn!(
                target: "taix_shell::tray",
                "ChangeWindowMessageFilterEx(TaskbarCreated) failed: {:?}",
                e
            );
        }
    }

    let registered = unsafe {
        let data = &*userdata_ptr;
        register_or_schedule(hwnd, data, 1);
        data.registered.get()
    };
    if registered {
        tracing::info!(target: "taix_shell::tray", "tray icon is visible; awaiting user interaction");
    } else {
        tracing::warn!(
            target: "taix_shell::tray",
            "tray icon not registered yet; message loop will keep retrying"
        );
    }

    let hwnd_value = hwnd.0 as isize;
    if let Err(e) = std::thread::Builder::new()
        .name("taix-tray-shutdown-watch".to_string())
        .spawn({
            let shutdown = shutdown.clone();
            move || {
                shutdown.wait();
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_value as *mut std::ffi::c_void)),
                        WM_APP_SHUTDOWN,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
    {
        let _ = unsafe { DestroyWindow(hwnd) };
        return Err(e.into());
    }

    tracing::info!(target: "taix_shell::tray", "entering message loop");
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    tracing::info!(target: "taix_shell::tray", "message loop finished; run_tray returning");
    Ok(())
}

fn load_icon() -> anyhow::Result<HICON> {
    let exe_dir = std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("failed to get exe directory"))?
        .to_path_buf();
    let icon_path = exe_dir.join("resources").join("icons").join("tai32.ico");

    if !icon_path.exists() {
        return Err(anyhow::anyhow!("icon not found: {}", icon_path.display()));
    }

    let path_wide = wide(&icon_path.to_string_lossy());

    unsafe {
        let icon = LoadImageW(
            None,
            PCWSTR::from_raw(path_wide.as_ptr()),
            IMAGE_ICON,
            32,
            32,
            LR_LOADFROMFILE | LR_DEFAULTSIZE,
        )?;
        Ok(HICON(icon.0))
    }
}

fn create_hidden_window(lp_param: *mut std::ffi::c_void) -> anyhow::Result<HWND> {
    let class_name: Vec<u16> = "TaixShellTrayClass\0".encode_utf16().collect();

    unsafe {
        let h_instance = GetModuleHandleW(None)?;

        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            lpszClassName: PCWSTR::from_raw(class_name.as_ptr()),
            hInstance: h_instance.into(),
            ..std::mem::zeroed()
        };

        if RegisterClassW(&wc) == 0 {
            // 可能已注册，忽略错误（类已存在是预期的）
        }

        // 窗口扩展样式完全匹配 tray-icon crate：
        // WS_EX_NOACTIVATE  — 不接受焦点
        // WS_EX_TRANSPARENT — 鼠标穿透（不可见窗口无需输入）
        // WS_EX_LAYERED     — 分层窗口
        // WS_EX_TOOLWINDOW  — 不显示在任务栏
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(class_name.as_ptr()),
            PCWSTR::null(), // 窗口名设为 NULL
            WS_OVERLAPPED,
            CW_USEDEFAULT,
            0, // height = 0
            CW_USEDEFAULT,
            0, // width = 0
            None,
            None,
            Some(h_instance.into()),
            Some(lp_param), // 通过 lpParam 传递 TrayUserData
        )?;

        Ok(hwnd)
    }
}

unsafe fn register_or_schedule(hwnd: HWND, data: &TrayUserData, attempt: u32) {
    if try_register_tray_icon(hwnd, ID_TRAYICON, data.icon) {
        data.registered.set(true);
        data.retry_attempt.set(0);
        let _ = KillTimer(Some(hwnd), TRAY_RETRY_TIMER_ID);
        if attempt > 1 {
            tracing::info!(
                target: "taix_shell::tray",
                "NIM_ADD ok after retry attempt={}",
                attempt
            );
        }
        return;
    }

    data.registered.set(false);
    if attempt <= 10 || attempt % 10 == 0 {
        tracing::warn!(
            target: "taix_shell::tray",
            "NIM_ADD failed attempt={} win32_error={} shell_window_valid={}; will retry",
            attempt,
            GetLastError().0,
            IsWindow(Some(GetShellWindow())).as_bool()
        );
    }
    let delay_ms = if attempt < 5 {
        1000
    } else if attempt < 10 {
        2000
    } else {
        5000
    };
    SetTimer(Some(hwnd), TRAY_RETRY_TIMER_ID, delay_ms, None);
}

unsafe fn try_register_tray_icon(hwnd: HWND, id: u32, icon: HICON) -> bool {
    let tooltip = wide("Taix");
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = id;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = icon;
    let mut tip_buf = [0u16; 128];
    let tip_len = tooltip.len().min(tip_buf.len());
    tip_buf[..tip_len].copy_from_slice(&tooltip[..tip_len]);
    nid.szTip = tip_buf;
    if Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() {
        return true;
    }
    Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
}
