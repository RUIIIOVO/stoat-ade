//! One non-modal feedback surface for the desktop window. Persistent conditions
//! come from application state; a temporary message never inherits their actions.
use super::App;
use crate::{
    dialog::{self, Button},
    settings::Settings,
    spacing as sp,
    visual::{self, icon, palette},
};
use egui::{Align2, Color32, Context, FontId, Id, Rect, Sense, vec2};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

impl Kind {
    fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Success => 3,
            Self::Info => 4,
            Self::Warning => 6,
            Self::Error => 8,
        })
    }

    fn symbol(self, p: &visual::Palette) -> (&'static str, Color32) {
        match self {
            Self::Info => ("info", p.accent),
            Self::Success => ("circle-check", p.positive),
            Self::Warning => ("circle-alert", p.waiting),
            Self::Error => ("circle-alert", p.negative),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Notice {
    kind: Kind,
    text: String,
    detail: Option<String>,
}

impl Notice {
    pub(super) fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            detail: None,
        }
    }

    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        if !detail.trim().is_empty() && detail != self.text {
            self.detail = Some(detail);
        }
        self
    }
}

#[derive(Debug)]
pub(super) struct Temporary {
    notice: Notice,
    started: Instant,
    remaining: Duration,
    last: Option<Instant>,
    expanded: bool,
}

impl Temporary {
    const ENTER: Duration = Duration::from_millis(160);
    const EXIT: Duration = Duration::from_millis(140);

    pub(super) fn new(notice: Notice) -> Self {
        Self {
            started: Instant::now(),
            remaining: notice.kind.duration(),
            notice,
            last: None,
            expanded: false,
        }
    }

    fn visibility(&self, ctx: &Context, now: Instant) -> f32 {
        if visual::motion::reduce_motion() || ctx.style().animation_time == 0. {
            return 1.;
        }
        let enter = now.duration_since(self.started).as_secs_f32() / Self::ENTER.as_secs_f32();
        let exit = self.remaining.as_secs_f32() / Self::EXIT.as_secs_f32();
        let t = enter.min(exit).min(1.);
        if t < 1. {
            ctx.request_repaint();
        }
        egui::emath::easing::quadratic_out(t)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offline {
    Path,
    Missing,
    Session,
    Startup,
    Disconnected,
    Reconnecting,
}

impl Offline {
    pub(super) fn classify(error: &str) -> Self {
        match error {
            stoat_herdr::INVALID_CORE_PATH => Self::Path,
            stoat_herdr::CORE_NOT_FOUND => Self::Missing,
            stoat_herdr::INVALID_SESSION => Self::Session,
            _ if error.starts_with("Herdr Core: ") => Self::Startup,
            _ => Self::Disconnected,
        }
    }

    fn message(self, s: &Settings) -> Notice {
        let (summary, hint) = match self {
            Self::Path => (
                s.t("本机的终端服务路径无效", "Invalid local terminal service path"),
                s.t("请将 STOAT_HERDR_BIN 设为 Herdr Core 的可执行文件绝对路径，或取消该设置以使用内置版本。修改后重新打开 Stoat。",
                    "Set STOAT_HERDR_BIN to the absolute path of the Herdr Core executable, or unset it to use the bundled version. Then reopen Stoat."),
            ),
            Self::Missing => (
                s.t("本机未找到 Herdr Core", "Herdr Core not found on this computer"),
                s.t("请重新安装完整的 Stoat 应用。使用源码版时，请安装 Herdr Core 或设置 STOAT_HERDR_BIN。",
                    "Reinstall the complete Stoat app. For a source build, install Herdr Core or set STOAT_HERDR_BIN."),
            ),
            Self::Session => (
                s.t("本机终端会话名称无效", "Invalid local terminal session name"),
                s.t("请取消 STOAT_HERDR_SESSION 设置，或使用仅含英文字母、数字、短横线和下划线的专用名称。不能使用 default。修改后重新打开 Stoat。",
                    "Unset STOAT_HERDR_SESSION or choose a dedicated name other than default using letters, digits, hyphens and underscores. Then reopen Stoat."),
            ),
            Self::Startup => (
                s.t("无法启动本机终端服务", "Cannot start the local terminal service"),
                s.t("请检查 Herdr Core 是否可执行，修复后再试。","Check that Herdr Core is executable and try again."),
            ),
            Self::Reconnecting => return Notice::new(Kind::Info, s.t("正在重新连接本机终端服务…", "Reconnecting to the local terminal service…")),
            Self::Disconnected => return Notice::new(Kind::Warning, s.t(
                "本机终端服务已断开，正在自动重连", "Local terminal service disconnected. Retrying…")),
        };
        Notice::new(Kind::Error, summary).detail(hint)
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Temporary(f32),
    Persistent,
    Reconnect,
    SaveError,
}

#[derive(Default)]
struct Interaction {
    paused: bool,
    dismiss: bool,
    retry: bool,
}

impl App {
    pub(super) fn notify(&mut self, notice: Notice) {
        if let Some(current) = &self.notification
            && (current.notice == notice
                || (current.notice.kind == Kind::Error
                    && matches!(notice.kind, Kind::Success | Kind::Info)))
        {
            return;
        }
        self.notification = Some(Temporary::new(notice));
    }

    pub fn notice(&mut self, message: impl Into<String>) {
        self.notify(Notice::new(Kind::Warning, message));
    }

    pub fn info(&mut self, message: impl Into<String>) {
        self.notify(Notice::new(Kind::Info, message));
    }

    pub fn success(&mut self, message: impl Into<String>) {
        self.notify(Notice::new(Kind::Success, message));
    }

    pub(super) fn failure(&mut self, message: &str, detail: impl Into<String>) {
        self.notify(Notice::new(Kind::Error, message).detail(detail));
    }

    pub fn service_offline(&self) -> bool {
        self.offline.is_some()
    }

    pub(super) fn show_notices(&mut self, ctx: &Context) {
        let s = &self.state.settings;
        let now = Instant::now();
        // Data loss warnings must remain visible even when a transient is active.
        if let Some(error) = &self.storage.error {
            let notice = Notice::new(
                Kind::Error,
                s.t(
                    "工作区未保存，Stoat 将自动重试",
                    "Workspace not saved. Stoat will retry automatically.",
                ),
            )
            .detail(format!(
                "{}\n{error}",
                s.t(
                    "请检查磁盘空间和工作区目录权限。",
                    "Check free disk space and workspace folder permissions.",
                )
            ));
            show(
                ctx,
                s,
                &notice,
                &mut self.save_error_expanded,
                Mode::SaveError,
            );
        } else {
            self.save_error_expanded = false;
        }
        if let Some(current) = &mut self.notification {
            if let Some(last) = current.last.take() {
                current.remaining = current.remaining.saturating_sub(now.duration_since(last));
            }
            if !current.remaining.is_zero() {
                let visibility = current.visibility(ctx, now);
                let result = show(
                    ctx,
                    s,
                    &current.notice,
                    &mut current.expanded,
                    Mode::Temporary(visibility),
                );
                if !result.dismiss {
                    if !result.paused && !current.expanded && ctx.input(|i| i.focused) {
                        current.last = Some(now);
                        if current.remaining > Temporary::EXIT {
                            ctx.request_repaint_after(current.remaining - Temporary::EXIT);
                        } else {
                            ctx.request_repaint_after(current.remaining);
                        }
                    } else {
                        // A hover during fade-out should leave a readable notice.
                        current.remaining = current.remaining.max(Temporary::EXIT);
                    }
                    return;
                }
            }
            self.notification = None;
            ctx.request_repaint();
        }
        if let Some(reason) = self.offline {
            let notice = reason.message(s);
            let mode = if reason == Offline::Disconnected {
                Mode::Reconnect
            } else {
                Mode::Persistent
            };
            let result = show(ctx, s, &notice, &mut self.offline_expanded, mode);
            if result.retry {
                self.reconnect(0);
            }
        }
    }
}

fn show(
    ctx: &Context,
    s: &Settings,
    notice: &Notice,
    expanded: &mut bool,
    mode: Mode,
) -> Interaction {
    let temporary = matches!(mode, Mode::Temporary(_));
    let compact =
        temporary && notice.detail.is_none() && matches!(notice.kind, Kind::Success | Kind::Info);
    let retry = matches!(mode, Mode::Reconnect);
    let mut result = Interaction::default();
    let key = Id::new((
        "window-notice",
        std::mem::discriminant(&mode),
        notice.kind,
        &notice.text,
    ));
    let visibility = if let Mode::Temporary(t) = mode { t } else { 1. };
    let (anchor, y) = if matches!(mode, Mode::SaveError) {
        (Align2::CENTER_BOTTOM, -sp::BLOCK_GAP)
    } else {
        (
            Align2::CENTER_TOP,
            sp::BAR + sp::BLOCK_GAP - sp::CONTROL_GAP * (1. - visibility),
        )
    };
    let area = egui::Area::new(key)
        .order(egui::Order::Foreground)
        .movable(false)
        .fade_in(!temporary && !visual::motion::reduce_motion())
        .sense(Sense::hover())
        .anchor(anchor, vec2(0., y))
        .show(ctx, |ui| {
            let p = palette(ctx);
            ui.multiply_opacity(visibility);
            let closeable = temporary && !compact;
            // Button hit areas already include 8 pt of horizontal padding.
            let left = 14.;
            let right = if closeable || retry || notice.detail.is_some() {
                left - sp::CONTROL_GAP
            } else {
                left
            };
            let frame = visual::popup_frame(ui.style(), 0.)
                .inner_margin(egui::Margin {
                    left: (left - 1.) as i8,
                    right: (right - 1.) as i8,
                    top: (sp::DETAIL_GAP - 1.) as i8,
                    bottom: (sp::DETAIL_GAP - 1.) as i8,
                })
                .corner_radius(sp::RADIUS_PANEL)
                .fill(p.surface)
                .stroke((1., p.line));
            let surface = frame.show(ui, |ui| {
                // Keep both the anchor and the action hitbox fixed on disclosure.
                let action = if retry {
                    let button = Button::link(s.t("重连", "Reconnect")).icon("rotate-ccw");
                    Some((button, button.width(ui)))
                } else if notice.detail.is_some() {
                    let open = Button::link(s.t("详情", "Details")).icon("chevron-down");
                    let close = Button::link(s.t("收起", "Hide")).icon("chevron-up");
                    Some((
                        if *expanded { close } else { open },
                        open.width(ui).max(close.width(ui)),
                    ))
                } else {
                    None
                };
                let action_width = action.map_or(0., |(_, w)| w + sp::CONTROL_GAP);
                let close_width = if closeable {
                    sp::HIT + sp::DETAIL_GAP
                } else {
                    0.
                };
                let icon_size = 18.;
                let leading = icon_size + sp::CONTROL_GAP;
                let max = (ctx.content_rect().width() - 2. * sp::BLOCK_GAP).min(sp::NOTICE_WIDTH)
                    - left
                    - right;
                let available = (max - leading - action_width - close_width).max(sp::HIT);
                let mut job = egui::text::LayoutJob::simple(
                    notice.text.clone(),
                    FontId::proportional(14.),
                    p.ink,
                    available,
                );
                job.wrap.max_rows = 3;
                for section in &mut job.sections {
                    section.format.line_height = Some(20.);
                }
                let text = ui.painter().layout_job(job);
                // A line box includes font ascent, descent and leading. Center
                // the visible glyphs on the icon, including fallback CJK fonts.
                let ink = if text.mesh_bounds.is_finite() {
                    text.mesh_bounds
                } else {
                    text.rect
                };
                let natural = leading + ink.width() + action_width + close_width;
                let width = if notice.detail.is_some() {
                    natural.max(sp::DIALOG_COMPACT - left - right)
                } else {
                    natural
                }
                .min(max);
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.;
                let height = sp::HIT + (text.size().y - 20.).max(0.);
                let row = ui.allocate_space(vec2(width, height)).1;
                let (glyph, color) = notice.kind.symbol(&p);
                let center = row.left_center() + vec2(icon_size / 2., 0.);
                icon(
                    ui.painter(),
                    center,
                    if retry { "cloud-off" } else { glyph },
                    icon_size,
                    color,
                );
                let start = row.left_center() + vec2(leading - ink.left(), -ink.center().y);
                if text.elided {
                    ui.interact(
                        Rect::from_min_size(start, text.size()),
                        key.with("full-text"),
                        Sense::hover(),
                    )
                    .on_hover_text(&notice.text);
                }
                ui.painter().galley(start, text, p.ink);
                let mut right = row.right_center();
                if closeable {
                    let close = Rect::from_center_size(
                        right - vec2(sp::HIT / 2., 0.),
                        vec2(sp::HIT, sp::HIT),
                    );
                    let dismiss = crate::controls::icon_button(
                        ui,
                        close,
                        "dismiss",
                        "x",
                        s.t("关闭提示", "Dismiss"),
                        true,
                    );
                    result.dismiss = dismiss.clicked();
                    result.paused |= dismiss.has_focus();
                    right.x -= close_width;
                }
                if let Some((button, button_width)) = action {
                    let area = Rect::from_center_size(
                        right - vec2(button_width / 2., 0.),
                        vec2(button_width, sp::HIT),
                    );
                    let response = button.at(ui, area, "notice-action");
                    result.paused |= response.has_focus();
                    if response.clicked() {
                        if retry {
                            result.retry = true;
                        } else {
                            *expanded = !*expanded;
                            ctx.request_repaint();
                        }
                    }
                }
                if *expanded && let Some(detail) = &notice.detail {
                    ui.add_space(sp::DETAIL_GAP);
                    let height = (ctx.content_rect().height() * 0.25).min(144.);
                    let bounds = Rect::from_min_size(
                        ui.cursor().min + vec2(leading, 0.),
                        vec2(width - leading, height),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| dialog::detail(ui, detail));
                    });
                    ui.add_space(sp::CONTROL_GAP);
                }
            });
            if compact {
                let response =
                    crate::controls::hit(ui, surface.response.rect, "dismiss", &notice.text);
                result.dismiss = response.clicked();
                result.paused |= response.has_focus();
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        response.rect,
                        sp::RADIUS_PANEL,
                        (1., p.focus),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        });
    result.paused |= area.response.contains_pointer();
    result
}
