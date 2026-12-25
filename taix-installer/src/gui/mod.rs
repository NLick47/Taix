//! 安装器图形界面（windui 原生控件）。

use std::thread;

use anyhow::Result;
use windui::prelude::*;

use crate::i18n::{Action, I18n};
use crate::install::{cleanup_install_dirs, cleanup_legacy_dlls};
use crate::platform;
use crate::platform::restore_backup;
use crate::sfx;

const WINDOW_WIDTH: i32 = 660;
const WINDOW_HEIGHT: i32 = 480;

const BG: u32 = 0xF7F7FA;
const TEXT: u32 = 0x1F1F1F;
const TEXT_SECONDARY: u32 = 0x6B6B6B;
const TEXT_MUTED: u32 = 0x9A9A9A;
const PRIMARY: u32 = 0x0078D4;
const SUCCESS: u32 = 0x4CAF50;
const ERROR: u32 = 0xE53935;
const TITLE_BUTTON: u32 = 0x60656B;

const APP_ICON_PNG: &[u8] = include_bytes!("../../resources/app_icon.png");
const GITHUB_URL: &str = "https://github.com/NLick47/Taix";

const LICENSE_TEXT: &str = "Copyright (c) 2024 to_mo_to\n\n\
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:\n\n\
The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.\n\n\
THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Ready,
    Busy,
    Error,
}

impl StatusKind {
    fn color(self) -> Color {
        match self {
            StatusKind::Ready => Color::hex(SUCCESS),
            StatusKind::Busy => Color::hex(PRIMARY),
            StatusKind::Error => Color::hex(ERROR),
        }
    }
}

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
    WorkerDone,
}

#[derive(Clone, Copy)]
struct Ui {
    action: Signal<Action>,
    action_label: Signal<String>,
    busy: Signal<bool>,
    can_primary: Signal<bool>,
    finished: Signal<bool>,
    status_kind: Signal<StatusKind>,
    status_text: Signal<String>,
    show_secondary: Signal<bool>,
    show_error: Signal<bool>,
    error_text: Signal<String>,
    show_progress: Signal<bool>,
    progress_title: Signal<String>,
    progress: Signal<f32>,
    progress_step: Signal<String>,
    progress_pct: Signal<String>,
    log: Signal<String>,
    show_finish: Signal<bool>,
    finish_title: Signal<String>,
    finish_desc: Signal<String>,
    dir: Signal<String>,
    confirm_close: Signal<bool>,
    show_license: Signal<bool>,
}

fn append_log(log: Signal<String>, line: &str) {
    log.update(|s| {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(line);
    });
}

#[link(name = "user32")]
extern "system" {
    fn GetDpiForSystem() -> u32;
}

fn system_dpi() -> u32 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 {
        96
    } else {
        dpi
    }
}

fn load_app_icon() -> Option<(u32, Vec<u8>)> {
    let img = Image::from_png_bytes(APP_ICON_PNG).ok()?;
    let size = img.width();
    if size == 0 || size != img.height() {
        return None;
    }
    Some((size, img.to_rgba()))
}

fn resample_icon(src_size: u32, src: &[u8], dst_size: u32) -> Vec<u8> {
    if src_size == 0
        || dst_size == 0
        || src.len() != (src_size as usize * src_size as usize * 4)
    {
        return Vec::new();
    }
    if src_size == dst_size {
        return src.to_vec();
    }

    let mut premul = Vec::with_capacity((src_size * src_size) as usize);
    for px in src.chunks_exact(4) {
        let a = px[3] as f32;
        premul.push([px[0] as f32 * a, px[1] as f32 * a, px[2] as f32 * a, a]);
    }

    let mut out = Vec::with_capacity((dst_size * dst_size * 4) as usize);
    if dst_size < src_size {
        let scale = src_size as f32 / dst_size as f32;
        for dy in 0..dst_size {
            let y0 = dy as f32 * scale;
            let y1 = (dy + 1) as f32 * scale;
            let sy0 = y0.floor() as u32;
            let sy1 = (y1.ceil() as u32).min(src_size);
            for dx in 0..dst_size {
                let x0 = dx as f32 * scale;
                let x1 = (dx + 1) as f32 * scale;
                let sx0 = x0.floor() as u32;
                let sx1 = (x1.ceil() as u32).min(src_size);
                let mut sum = [0f32; 4];
                let mut wsum = 0f32;
                for sy in sy0..sy1 {
                    let wy = y1.min((sy + 1) as f32) - y0.max(sy as f32);
                    if wy <= 0.0 {
                        continue;
                    }
                    for sx in sx0..sx1 {
                        let wx = x1.min((sx + 1) as f32) - x0.max(sx as f32);
                        if wx <= 0.0 {
                            continue;
                        }
                        let w = wx * wy;
                        let p = premul[(sy * src_size + sx) as usize];
                        for c in 0..4 {
                            sum[c] += p[c] * w;
                        }
                        wsum += w;
                    }
                }
                if wsum <= 0.0 || sum[3] <= 0.0 {
                    out.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    let inv_a = 1.0 / sum[3];
                    out.push((sum[0] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push((sum[1] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push((sum[2] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push((sum[3] / wsum).round().clamp(0.0, 255.0) as u8);
                }
            }
        }
    } else {
        let scale = src_size as f32 / dst_size as f32;
        for dy in 0..dst_size {
            let fy = ((dy as f32 + 0.5) * scale - 0.5).clamp(0.0, (src_size - 1) as f32);
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(src_size - 1);
            let ty = fy - y0 as f32;
            for dx in 0..dst_size {
                let fx = ((dx as f32 + 0.5) * scale - 0.5).clamp(0.0, (src_size - 1) as f32);
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(src_size - 1);
                let tx = fx - x0 as f32;
                let p00 = premul[(y0 * src_size + x0) as usize];
                let p10 = premul[(y0 * src_size + x1) as usize];
                let p01 = premul[(y1 * src_size + x0) as usize];
                let p11 = premul[(y1 * src_size + x1) as usize];
                let mut sum = [0f32; 4];
                for c in 0..4 {
                    let top = p00[c] + (p10[c] - p00[c]) * tx;
                    let bottom = p01[c] + (p11[c] - p01[c]) * tx;
                    sum[c] = top + (bottom - top) * ty;
                }
                if sum[3] <= 0.0 {
                    out.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    let inv_a = 1.0 / sum[3];
                    out.push((sum[0] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push((sum[1] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push((sum[2] * inv_a).round().clamp(0.0, 255.0) as u8);
                    out.push(sum[3].round().clamp(0.0, 255.0) as u8);
                }
            }
        }
    }
    out
}

fn app_icon() -> IconSource {
    match load_app_icon() {
        Some((src_size, rgba)) => IconSource::sized(move |size| {
            let size = size.max(1);
            let scaled = resample_icon(src_size, &rgba, size);
            WindowIcon::from_rgba(size, size, scaled).unwrap_or_else(|| brand_icon_at(size))
        }),
        None => brand_icon(),
    }
}

fn icon_element(logical_size: i32) -> Element {
    let px = ((logical_size.max(1) as u32 * system_dpi() + 48) / 96).max(1);
    let Some((src_size, rgba)) = load_app_icon() else {
        return Element::image_bytes(APP_ICON_PNG).size(logical_size, logical_size);
    };
    let scaled = resample_icon(src_size, &rgba, px);
    Element::image_rgba(px, px, &scaled).size(logical_size, logical_size)
}

fn installer_theme() -> Theme {
    let mut t = Theme::default();
    t.palette.accent = Color::hex(PRIMARY);
    t.palette.accent_hover = Color::hex(0x106EBE);
    t.palette.accent_active = Color::hex(0x0B5A9E);
    t.palette.accent_text = Some(Color::hex(PRIMARY));
    t.palette.on_accent = Color::WHITE;
    t.palette.bg = Color::hex(BG);
    t.palette.surface = Color::WHITE;
    t.palette.surface_alt = Color::hex(0xF2F2F6);
    t.palette.text = Color::hex(TEXT);
    t.palette.text_muted = Color::hex(TEXT_SECONDARY);
    t.palette.text_subtle = Color::hex(TEXT_MUTED);
    t.palette.text_disabled = Color::hex(0xAEAEB2);
    t.palette.border = Color::rgba(0, 0, 0, 26);
    t.palette.divider = Color::rgba(0, 0, 0, 15);
    t.palette.track = Color::hex(0xE8E8ED);
    t.palette.placeholder = Color::hex(TEXT_MUTED);
    t.palette.danger = Color::hex(ERROR);
    t.palette.success = Color::hex(SUCCESS);

    t.metrics.control_h = 34;
    t.metrics.control_h_sm = 30;
    t.metrics.corner_md = 6.0;
    t.metrics.corner_lg = 10.0;

    t.button.corner = Some(6.0);

    t.progress.track = Some(Color::hex(0xE8E8ED));
    t.progress.fill = Some(Color::hex(PRIMARY));

    t.link.color = Some(Color::hex(TEXT_MUTED));
    t.link.hover = Some(Color::hex(TEXT_SECONDARY));
    t.link.pressed = Some(Color::hex(TEXT));

    t.modal.scrim = Some(Color::rgba(0, 0, 0, 96));
    t
}

fn start_action(kind: Action, ui: Ui, i18n: I18n, tx: Sender<InstEvent>) {
    if ui.busy.get() {
        return;
    }

    ui.busy.set(true);
    ui.action.set(kind);
    ui.action_label.set(i18n.action_label(kind).to_string());
    ui.finished.set(false);
    ui.show_error.set(false);
    ui.show_secondary.set(false);
    ui.show_finish.set(false);
    ui.show_progress.set(true);
    ui.error_text.set(String::new());
    ui.log.set(String::new());
    ui.progress.set(0.0);
    ui.progress_pct.set(String::from("0%"));
    ui.progress_step.set(String::new());
    ui.can_primary.set(false);
    ui.progress_title.set(i18n.progress_title(kind).to_string());
    ui.status_kind.set(StatusKind::Busy);

    let dir = ui.dir.get();
    let dir = if dir.trim().is_empty() {
        None
    } else {
        Some(dir)
    };

    thread::spawn(move || {
        let result = match kind {
            Action::Install => run_install_with_progress(dir, &tx, i18n),
            Action::Update => run_update_with_progress(dir, &tx, i18n),
            Action::Uninstall => run_uninstall_with_progress(dir, &tx, i18n),
        };
        match result {
            Ok(msg) => {
                let _ = tx.send(InstEvent::Complete(msg));
            }
            Err(e) => {
                let _ = tx.send(InstEvent::Error(format!("{e}")));
            }
        }
        let _ = tx.send(InstEvent::WorkerDone);
    });
}

pub fn run_gui() {
    let i18n = I18n::detect();

    let has_payload = sfx::has_payload();
    let existing_install = platform::read_install_location();
    let default_dir = <() as platform::Platform>::default_install_dir();
    let installed = existing_install.is_some();
    let initial_dir = existing_install.as_ref().cloned().unwrap_or(default_dir);

    let initial_status = if !has_payload {
        (StatusKind::Error, i18n.status_invalid().to_string())
    } else if let Some(ref path) = existing_install {
        (
            StatusKind::Ready,
            i18n.status_installed(&path.to_string_lossy()),
        )
    } else {
        (StatusKind::Ready, i18n.status_ready_install().to_string())
    };

    let initial_action = if installed {
        Action::Update
    } else {
        Action::Install
    };

    let ui = Ui {
        action: signal(initial_action),
        action_label: signal(i18n.action_label(initial_action).to_string()),
        busy: signal(false),
        can_primary: signal(has_payload),
        finished: signal(false),
        status_kind: signal(initial_status.0),
        status_text: signal(initial_status.1),
        show_secondary: signal(installed),
        show_error: signal(false),
        error_text: signal(String::new()),
        show_progress: signal(false),
        progress_title: signal(String::new()),
        progress: signal(0.0f32),
        progress_step: signal(String::new()),
        progress_pct: signal(String::from("0%")),
        log: signal(String::new()),
        show_finish: signal(false),
        finish_title: signal(String::new()),
        finish_desc: signal(String::new()),
        dir: signal(initial_dir.to_string_lossy().into_owned()),
        confirm_close: signal(false),
        show_license: signal(false),
    };

    let mut app = App::new(i18n.window_title(), WINDOW_WIDTH, WINDOW_HEIGHT)
        .icon(app_icon())
        .theme(installer_theme())
        .frameless()
        .system_menu(false)
        .resizable(false)
        .centered()
        .bg(Color::hex(BG));

    let tx = app.channel::<InstEvent>(move |_ctx, evt| match evt {
        InstEvent::Progress {
            step,
            total,
            message,
        } => {
            let pct = if total > 0 {
                ((step as f32 * 100.0 / total as f32).round() as u32).clamp(5, 100)
            } else {
                5
            };
            ui.progress.set(pct as f32 / 100.0);
            ui.progress_pct.set(format!("{pct}%"));
            ui.progress_step.set(i18n.step_counter(step, total));
            append_log(ui.log, &format!("[{step}/{total}] {message}"));
        }
        InstEvent::StatusText(message) => append_log(ui.log, &message),
        InstEvent::Extracting => append_log(ui.log, i18n.progress_extracting()),
        InstEvent::Complete(message) => {
            let action = ui.action.get();
            ui.progress.set(1.0);
            ui.progress_pct.set(String::from("100%"));
            ui.show_progress.set(false);
            ui.finish_title.set(i18n.complete_title(action).to_string());
            ui.finish_desc.set(message);
            ui.show_finish.set(true);
            ui.finished.set(true);
            ui.busy.set(false);
            ui.can_primary.set(true);
            ui.action_label.set(i18n.action_finish().to_string());
            ui.status_kind.set(StatusKind::Ready);
            ui.status_text.set(i18n.status_done(action).to_string());
        }
        InstEvent::Error(message) => {
            ui.error_text.set(message);
            ui.show_error.set(true);
            ui.busy.set(false);
            ui.can_primary.set(true);
            ui.action_label.set(i18n.action_retry().to_string());
            ui.status_kind.set(StatusKind::Error);
            ui.status_text.set(i18n.error_title().to_string());
        }
        InstEvent::WorkerDone => {
            ui.busy.set(false);
        }
    });

    let confirm_close = ui.confirm_close;
    let busy = ui.busy;
    app = app.on_close_request(move |ctx| {
        if busy.get() {
            confirm_close.set(true);
            ctx.mark_dirty_all();
            false
        } else {
            true
        }
    });

    let ui_tree = build_ui(i18n, ui, tx, installed);
    app.content(ui_tree).run();
}

fn build_ui(i18n: I18n, ui: Ui, tx: Sender<InstEvent>, installed: bool) -> Element {
    let titlebar = Element::row()
        .width_match()
        .height(36)
        .cross(Align::Stretch)
        .window_drag()
        .child(
            Element::row()
                .cross(Align::Center)
                .padding_xy(14, 0)
                .spacing(8)
                .child(icon_element(16))
                .child(
                    Element::label(i18n.window_title())
                        .font_size(12.0)
                        .fg(Color::hex(TEXT_SECONDARY)),
                ),
        )
        .child(Element::flex_spacer())
        .child(Element::window_button(WindowButtonKind::Minimize).fg(Color::hex(TITLE_BUTTON)))
        .child(Element::window_button(WindowButtonKind::Close).fg(Color::hex(TITLE_BUTTON)));

    let brand = Element::stack().width(140).child(
        Element::col()
            .width_match()
            .cross(Align::Center)
            .spacing(10)
            .padding_edges(Insets::new(0, 0, 0, 14))
            .child(
                Element::stack()
                    .size(72, 72)
                    .corner(18.0)
                    .bg(Color::hex(0xE8E8ED))
                    .shadow(Shadow::new(0.0, 6.0, 20.0, Color::rgba(0, 120, 212, 76)))
                    .child(icon_element(36).align(Align::Center)),
            )
            .child(
                Element::label("Taix")
                    .font_size(20.0)
                    .font_weight(650)
                    .fg(Color::hex(TEXT)),
            )
            .child(
                Element::label(i18n.brand_desc())
                    .font_size(12.0)
                    .line_height(1.4)
                    .fg(Color::hex(TEXT_SECONDARY))
                    .width_match()
                    .text_align(Align::Center),
            )
            .align(Align::Center),
    );

    let path_group = Element::col()
        .width_match()
        .spacing(6)
        .margin_edges(Insets::new(0, 0, 0, 6))
        .child(
            Element::label(i18n.path_label())
                .font_size(11.0)
                .font_weight(550)
                .fg(Color::hex(TEXT_MUTED))
                .width_match(),
        )
        .child(
            Element::row()
                .width_match()
                .spacing(6)
                .child(
                    // 只读展示框：避开 TextInput 内置的固定语言右键菜单。
                    Element::row()
                        .weight(1.0)
                        .height(34)
                        .cross(Align::Center)
                        .padding_xy(12, 0)
                        .bg_when(move || {
                            if installed || ui.busy.get() {
                                Color::hex(0xF2F2F6)
                            } else {
                                Color::WHITE
                            }
                        })
                        .border(Color::rgba(0, 0, 0, 20), 1)
                        .corner(6.0)
                        .opacity_when(move || {
                            if installed || ui.busy.get() {
                                0.55
                            } else {
                                1.0
                            }
                        })
                        .child(
                            Element::label(ui.dir)
                                .font_size(13.0)
                                .fg(Color::hex(TEXT))
                                .width_match()
                                .max_lines(1)
                                .truncate(Truncate::End)
                                .tooltip(ui.dir),
                        ),
                )
                .child({
                    let dir = ui.dir;
                    Element::button("…")
                        .font_size(14.0)
                        .outline_soft()
                        .neutral()
                        .size(34, 34)
                        .tooltip(i18n.browse())
                        .visible_when(move || !installed)
                        .enabled_when(move || !ui.busy.get())
                        .on_click(move |ctx| {
                            let mut dialog = PickDialog::new().title(i18n.browse_title());
                            let current = dir.get();
                            if !current.is_empty() {
                                let path = std::path::PathBuf::from(current);
                                if path.is_dir() {
                                    dialog = dialog.directory(path);
                                }
                            }
                            ctx.request_pick_folder(dialog, move |picked| {
                                if let Some(path) = picked {
                                    dir.set(path.to_string_lossy().into_owned());
                                }
                            });
                        })
                }),
        );

    let primary_tx = tx.clone();
    let button_row = Element::row()
        .width_match()
        .spacing(8)
        .margin_edges(Insets::new(0, 16, 0, 0))
        .child(
            Element::button(ui.action_label)
                .font_size(13.0)
                .font_weight(550)
                .height(36)
                .weight(1.0)
                .enabled_signal(ui.can_primary)
                .on_click(move |ctx| {
                    if ui.busy.get() {
                        return;
                    }
                    if ui.finished.get() {
                        ctx.force_close();
                        return;
                    }
                    start_action(ui.action.get(), ui, i18n, primary_tx.clone());
                }),
        )
        .child(
            Element::button(i18n.action_uninstall())
                .font_size(13.0)
                .font_weight(550)
                .height(36)
                .outline_soft()
                .neutral()
                .visible_signal(ui.show_secondary)
                .on_click(move |_| {
                    if ui.busy.get() {
                        return;
                    }
                    start_action(Action::Uninstall, ui, i18n, tx.clone());
                }),
        );

    let status_kind = ui.status_kind;
    let status_row = Element::row()
        .width_match()
        .cross(Align::Center)
        .spacing(6)
        .margin_edges(Insets::new(0, 12, 0, 0))
        .child(
            Element::leaf()
                .size(6, 6)
                .corner(3.0)
                .bg_when(move || status_kind.get().color()),
        )
        .child(
            Element::label(ui.status_text)
                .font_size(12.0)
                .fg(Color::hex(TEXT_SECONDARY))
                .weight(1.0)
                .max_lines(1)
                .truncate(Truncate::End),
        );

    let error_bar = Element::label(ui.error_text)
        .font_size(12.0)
        .line_height(1.5)
        .fg(Color::hex(ERROR))
        .width_match()
        .padding_xy(12, 7)
        .bg(Color::rgba(229, 57, 53, 15))
        .border(Color::rgba(229, 57, 53, 31), 1)
        .corner(6.0)
        .margin_edges(Insets::new(0, 8, 0, 0))
        .visible_signal(ui.show_error);

    let progress_section = Element::col()
        .width_match()
        .margin_edges(Insets::new(0, 12, 0, 0))
        .visible_signal(ui.show_progress)
        .child(
            Element::label(ui.progress_title)
                .font_size(13.0)
                .font_weight(600)
                .fg(Color::hex(TEXT))
                .width_match()
                .margin_edges(Insets::new(0, 0, 0, 8)),
        )
        .child(Element::progress(ui.progress).width_match())
        .child(
            Element::row()
                .width_match()
                .cross(Align::Center)
                .margin_edges(Insets::new(0, 4, 0, 8))
                .child(
                    Element::label(ui.progress_step)
                        .font_size(11.0)
                        .fg(Color::hex(TEXT_MUTED))
                        .weight(1.0),
                )
                .child(
                    Element::label(ui.progress_pct)
                        .font_size(13.0)
                        .font_weight(550)
                        .fg(Color::hex(PRIMARY)),
                ),
        )
        .child(
            Element::scroll()
                .width_match()
                .height(52)
                .bg(Color::hex(0xF2F2F6))
                .corner(6.0)
                .padding_edges(Insets::new(10, 6, 10, 6))
                .stick_to_bottom(true)
                .child(
                    Element::label(ui.log)
                        .font_size(11.0)
                        .line_height(1.6)
                        .fg(Color::hex(TEXT_SECONDARY))
                        .width_match(),
                ),
        );

    let finish_section = Element::row()
        .width_match()
        .cross(Align::Center)
        .spacing(14)
        .padding_edges(Insets::new(16, 14, 16, 14))
        .bg(Color::rgba(76, 175, 80, 20))
        .border(Color::rgba(76, 175, 80, 38), 1)
        .corner(10.0)
        .margin_edges(Insets::new(0, 12, 0, 0))
        .visible_signal(ui.show_finish)
        .child(
            Element::stack()
                .size(42, 42)
                .corner(21.0)
                .bg(Color::hex(SUCCESS))
                .shadow(Shadow::new(0.0, 3.0, 10.0, Color::rgba(76, 175, 80, 64)))
                .child(
                    Element::label("✓")
                        .font_size(18.0)
                        .font_weight(700)
                        .fg(Color::WHITE)
                        .align(Align::Center),
                ),
        )
        .child(
            Element::col()
                .weight(1.0)
                .spacing(2)
                .child(
                    Element::label(ui.finish_title)
                        .font_size(14.0)
                        .font_weight(650)
                        .fg(Color::hex(TEXT))
                        .width_match(),
                )
                .child(
                    Element::label(ui.finish_desc)
                        .font_size(12.0)
                        .line_height(1.5)
                        .fg(Color::hex(TEXT_SECONDARY))
                        .width_match(),
                ),
        );

    let action_col = Element::col()
        .width_match()
        .padding_edges(Insets::new(0, 0, 0, 12))
        .child(path_group)
        .child(button_row)
        .child(status_row)
        .child(error_bar)
        .child(progress_section)
        .child(finish_section)
        .align(Align::Center);

    let action_panel = Element::stack().weight(1.0).child(action_col);

    let main = Element::row()
        .width_match()
        .weight(1.0)
        .cross(Align::Stretch)
        .padding_edges(Insets::new(28, 24, 28, 0))
        .child(brand)
        .child(
            Element::leaf()
                .width(1)
                .margin_xy(28, 0)
                .bg(Color::rgba(0, 0, 0, 15)),
        )
        .child(action_panel);

    let show_license = ui.show_license;
    let bottom_bar = Element::row()
        .width_match()
        .height(38)
        .cross(Align::Center)
        .border_edges(Edges::TOP)
        .border_role(Role::Divider, 1)
        .child(Element::flex_spacer())
        .child(
            Element::row()
                .cross(Align::Center)
                .spacing(16)
                .child(
                    Element::link(i18n.license_title())
                        .underline(false)
                        .font_size(11.0)
                        .on_click(move |_| show_license.set(true)),
                )
                .child(
                    Element::link("GitHub")
                        .url(GITHUB_URL)
                        .underline(false)
                        .font_size(11.0)
                        .tooltip(GITHUB_URL),
                ),
        )
        .child(Element::flex_spacer());

    let root_col = Element::col()
        .fill()
        .bg(Color::hex(BG))
        .child(titlebar)
        .child(Element::divider())
        .child(main)
        .child(bottom_bar);

    let confirm_dialog = Element::dialog(
        ui.confirm_close,
        Element::col()
            .width(380)
            .bg(Color::WHITE)
            .corner(12.0)
            .padding(20)
            .spacing(14)
            .child(
                Element::label(i18n.confirm_close_title())
                    .font_size(16.0)
                    .font_weight(600)
                    .fg(Color::hex(TEXT))
                    .width_match(),
            )
            .child(
                Element::label(i18n.confirm_close_msg())
                    .font_size(13.0)
                    .line_height(1.5)
                    .fg(Color::hex(TEXT_SECONDARY))
                    .width_match(),
            )
            .child(
                Element::row()
                    .width_match()
                    .spacing(8)
                    .cross(Align::Center)
                    .child(Element::flex_spacer())
                    .child(
                        Element::button(i18n.cancel())
                            .font_size(13.0)
                            .height(34)
                            .outline_soft()
                            .neutral()
                            .on_click(move |_| ui.confirm_close.set(false)),
                    )
                    .child(
                        Element::button(i18n.confirm_exit())
                            .font_size(13.0)
                            .height(34)
                            .danger()
                            .on_click(move |ctx| {
                                ui.confirm_close.set(false);
                                ctx.force_close();
                            }),
                    ),
            ),
    );

    let license_dialog = Element::dialog(
        ui.show_license,
        Element::col()
            .width(480)
            .bg(Color::WHITE)
            .corner(12.0)
            .padding(20)
            .spacing(14)
            .child(
                Element::label(i18n.license_title())
                    .font_size(16.0)
                    .font_weight(600)
                    .fg(Color::hex(TEXT))
                    .width_match(),
            )
            .child(
                Element::scroll()
                    .width_match()
                    .height(220)
                    .padding_edges(Insets::new(12, 10, 12, 10))
                    .bg(Color::hex(0xF2F2F6))
                    .corner(6.0)
                    .child(
                        Element::label(LICENSE_TEXT)
                            .font_size(11.0)
                            .line_height(1.6)
                            .fg(Color::hex(TEXT_SECONDARY))
                            .width_match(),
                    ),
            )
            .child(
                Element::row()
                    .width_match()
                    .cross(Align::Center)
                    .child(Element::flex_spacer())
                    .child(
                        Element::button(i18n.close())
                            .font_size(13.0)
                            .height(34)
                            .outline_soft()
                            .neutral()
                            .on_click(move |_| ui.show_license.set(false)),
                    ),
            ),
    );

    Element::stack()
        .fill()
        .bg(Color::hex(BG))
        .child(root_col)
        .child(license_dialog)
        .child(confirm_dialog)
}

fn progress(tx: &Sender<InstEvent>, step: u32, total: u32, message: &str) {
    let _ = tx.send(InstEvent::Progress {
        step,
        total,
        message: message.to_string(),
    });
}

fn run_install_with_progress(
    dir: Option<String>,
    tx: &Sender<InstEvent>,
    i18n: I18n,
) -> Result<String> {
    if !sfx::has_payload() {
        anyhow::bail!("{}", i18n.err_invalid_installer());
    }

    let dest = if let Some(ref d) = dir {
        std::path::PathBuf::from(d)
    } else {
        <() as platform::Platform>::default_install_dir()
    };

    progress(tx, 1, 4, i18n.step_check_process());
    if let Err(proc_name) = platform::stop_running_processes() {
        return Err(anyhow::anyhow!(
            "{}",
            i18n.err_cannot_stop_process(&proc_name)
        ));
    }

    progress(tx, 2, 4, i18n.step_extract());
    let _ = tx.send(InstEvent::Extracting);
    sfx::extract_to(&dest, i18n.err_invalid_installer())?;
    let _ = cleanup_legacy_dlls(&dest);

    progress(tx, 3, 4, i18n.step_shortcut());
    let client_exe = dest.join("Taix.exe");
    let start_menu_dir = <() as platform::Platform>::start_menu_dir();
    let start_menu_sc = start_menu_dir.join("Taix.lnk");
    if client_exe.exists() {
        <() as platform::Platform>::create_shortcut(&client_exe, &start_menu_sc, "Taix")?;
    }

    progress(tx, 4, 4, i18n.step_register_startup());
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
    tx: &Sender<InstEvent>,
    i18n: I18n,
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

    progress(tx, 1, 5, i18n.step_stop_process());
    if let Err(proc_name) = platform::stop_running_processes() {
        return Err(anyhow::anyhow!(
            "{}",
            i18n.err_cannot_stop_process(&proc_name)
        ));
    }

    progress(tx, 2, 5, i18n.step_backup());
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

    progress(tx, 3, 5, i18n.step_extract_update());
    let _ = tx.send(InstEvent::Extracting);
    sfx::extract_to(&install_dir, i18n.err_invalid_installer())?;
    let _ = cleanup_legacy_dlls(&install_dir);

    progress(tx, 4, 5, i18n.step_verify());
    let critical_files = [
        "Taix.exe",
        "taix-shell.exe",
        "taix-server.exe",
        "taix-monitor-windows.exe",
    ];
    for file in &critical_files {
        if !install_dir.join(file).exists() {
            let _ = tx.send(InstEvent::StatusText(i18n.msg_restore_backup().to_string()));
            restore_backup(&backup_dir, &install_dir)?;
            anyhow::bail!("{}", i18n.err_missing_file(file));
        }
    }

    progress(tx, 5, 5, i18n.step_restart());
    let shell_exe = install_dir.join("taix-shell.exe");
    <() as platform::Platform>::register_startup(&shell_exe, platform::TASK_NAME)?;
    let _ = <() as platform::Platform>::start_process(&shell_exe);

    thread::sleep(std::time::Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&backup_dir);
    platform::save_install_location(&install_dir)?;

    Ok(i18n.complete_update(&install_dir.display().to_string()))
}

fn run_uninstall_with_progress(
    dir: Option<String>,
    tx: &Sender<InstEvent>,
    i18n: I18n,
) -> Result<String> {
    let install_dir = if let Some(ref d) = dir {
        std::path::PathBuf::from(d)
    } else {
        platform::detect_install_dir()
    };

    if !install_dir.exists() {
        anyhow::bail!("{}", i18n.err_install_dir_not_exist());
    }

    progress(tx, 1, 4, i18n.step_stop_process());
    if let Err(proc_name) = platform::stop_running_processes() {
        return Err(anyhow::anyhow!(
            "{}",
            i18n.err_cannot_stop_process(&proc_name)
        ));
    }

    progress(tx, 2, 4, i18n.step_remove_shortcut());
    let start_menu_sc = <() as platform::Platform>::start_menu_dir().join("Taix.lnk");
    let desktop_sc = <() as platform::Platform>::desktop_dir().join("Taix.lnk");
    let _ = <() as platform::Platform>::remove_shortcut(&start_menu_sc);
    let _ = <() as platform::Platform>::remove_shortcut(&desktop_sc);

    progress(tx, 3, 4, i18n.step_unregister());
    let _ = <() as platform::Platform>::unregister_startup(platform::TASK_NAME);

    #[cfg(target_os = "windows")]
    {
        use crate::platform::CREATE_NO_WINDOW;
        use std::os::windows::process::CommandExt;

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

    progress(tx, 4, 4, i18n.step_delete_files());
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
    if let Err(detail) = cleanup_install_dirs(&install_dir) {
        return Err(anyhow::anyhow!(
            "{}",
            i18n.err_cleanup_install_dirs(&detail)
        ));
    }

    platform::remove_install_location()?;

    Ok(i18n.complete_uninstall().to_string())
}
