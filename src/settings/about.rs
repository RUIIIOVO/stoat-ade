use super::{Dialog, controls::*, licenses::Reader, sp};
use crate::{
    app::App,
    visual::{self, icon, palette},
};
use egui::{Align2, CornerRadius, FontFamily, FontId, OpenUrl, Ui, vec2};
use std::env;

const REPOSITORY: &str = "https://github.com/RUIIIOVO/stoat-ade";
const VERSION: &str = env!("CARGO_PKG_VERSION");

// Only include product metadata. In particular, never include the executable
// path, user name, host configuration, or workspace in a public issue.
fn version_info() -> String {
    let mut info = format!("Stoat {VERSION}");
    if let Some(build) = option_env!("STOAT_BUILD_REVISION") {
        info.push_str(&format!(" ({build})"));
    }
    let os = match env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    };
    info.push_str(&format!("\n{os}"));
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        && out.status.success()
    {
        info.push(' ');
        info.push_str(String::from_utf8_lossy(&out.stdout).trim());
    }
    info.push_str(&format!(" · {}", env::consts::ARCH));
    if let Some(core) = option_env!("STOAT_BUNDLED_CORE") {
        info.push_str(&format!("\nHerdr Core (bundled) {core}"));
    }
    info
}

enum Destination {
    Web(&'static str),
    Stoat,
    ThirdParty,
}

struct Link<'a>(&'a str, &'a str, Destination);

fn links(ui: &mut Ui, title: &str, rows: &[Link<'_>]) -> Option<Dialog> {
    let mut dialog = None;
    let p = palette(ui.ctx());
    group(ui, title, |ui| {
        for (i, Link(label, detail, dest)) in rows.iter().enumerate() {
            let content = row_rect(ui, sp::SETTINGS_ROW);
            // The entire row is interactive. Only the outer corners follow the card.
            let area = content.expand2(vec2(sp::SETTINGS_INSET, 0.));
            let response = hit(ui, area, ("about-link", title, i), label);
            let hover = visual::hover(&response);
            let top = if i == 0 { sp::RADIUS_PANEL as u8 } else { 0 };
            let bottom = if i + 1 == rows.len() {
                sp::RADIUS_PANEL as u8
            } else {
                0
            };
            ui.painter().rect_filled(
                area,
                CornerRadius {
                    nw: top,
                    ne: top,
                    sw: bottom,
                    se: bottom,
                },
                p.hover.gamma_multiply(hover),
            );
            if i != 0 {
                rule(ui, content, 0.);
            }
            let glyph = match dest {
                Destination::Web(_) => "external-link",
                _ => "chevron-right",
            };
            icon(
                ui.painter(),
                content.right_center() - vec2(sp::TITLE_TRAILING / 2., 0.),
                glyph,
                sp::TITLE_TRAILING,
                p.muted.lerp_to_gamma(p.accent, hover),
            );
            let end = content.right_center() - vec2(sp::TITLE_TRAILING + sp::ITEM_GAP, 0.);
            let detail = text(ui, end, Align2::RIGHT_CENTER, detail, 13., p.muted);
            let mut name = content;
            name.max.x = detail.left() - sp::ITEM_GAP;
            title_detail(ui, name, label, "");
            if response.clicked() {
                match dest {
                    Destination::Web(path) => ui
                        .ctx()
                        .open_url(OpenUrl::new_tab(format!("{REPOSITORY}{path}"))),
                    Destination::Stoat => dialog = Some(Dialog::Licenses(Reader::stoat())),
                    Destination::ThirdParty => {
                        dialog = Some(Dialog::Licenses(Reader::third_party()))
                    }
                }
            }
        }
    });
    dialog
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let s = &app.state.settings;
    let p = palette(ui.ctx());
    let brand = row_rect(ui, 80.);
    icon(ui.painter(), brand.center(), "stoat", brand.height(), p.ink);
    ui.add_space(sp::ITEM_GAP);
    let name = row_rect(ui, 24.);
    ui.painter().text(
        name.center(),
        Align2::CENTER_CENTER,
        "Stoat",
        FontId::new(20., FontFamily::Name("Strong".into())),
        p.ink,
    );
    ui.add_space(sp::DETAIL_GAP);
    let version_row = row_rect(ui, 20.);
    let version = text(
        ui,
        version_row.center(),
        Align2::CENTER_CENTER,
        VERSION,
        13.,
        p.muted,
    );
    let copy = egui::Rect::from_center_size(
        version.right_center() + vec2(sp::DETAIL_GAP + sp::HIT / 2., 0.),
        egui::Vec2::splat(sp::HIT),
    );
    // One continuous target keeps the icon visible across the gap and lets
    // keyboard users discover the action without moving the pointer.
    let hint = s.t("复制版本信息", "Copy version info");
    let action = hit(ui, version.union(copy), "copy-version", hint);
    let visible = icon_opacity(
        ui,
        action.id,
        if action.hovered() || action.has_focus() {
            1.
        } else {
            0.
        },
    );
    let emphasis = icon_opacity(
        ui,
        action.id.with("accent"),
        if ui.rect_contains_pointer(copy) || action.has_focus() {
            1.
        } else {
            0.
        },
    );
    if visible > 0. {
        icon(
            ui.painter(),
            copy.center(),
            "copy",
            sp::TITLE_TRAILING,
            p.muted
                .lerp_to_gamma(p.accent, emphasis)
                .gamma_multiply(visible),
        );
    }
    let copied = action.on_hover_text(hint).clicked();
    ui.add_space(sp::SETTINGS_GAP);
    links(
        ui,
        s.t("帮助与反馈", "Help & feedback"),
        &[
            Link(
                s.t("使用说明", "User guide"),
                "",
                Destination::Web("#readme"),
            ),
            Link(
                s.t("项目主页", "Project home"),
                "GitHub",
                Destination::Web(""),
            ),
            Link(
                s.t("反馈问题或建议", "Report an issue or suggest a feature"),
                s.t("在 GitHub 公开提交", "Public on GitHub"),
                Destination::Web("/issues/new"),
            ),
        ],
    );
    if let Some(dialog) = links(
        ui,
        s.t("开源许可", "Open source licenses"),
        &[
            Link(
                s.t("Stoat 许可证", "Stoat license"),
                "MIT",
                Destination::Stoat,
            ),
            Link(
                s.t("第三方许可", "Third-party licenses"),
                "",
                Destination::ThirdParty,
            ),
        ],
    ) {
        app.settings_ui.dialog = Some(dialog);
    }
    let footer = row_rect(ui, 20.);
    text(
        ui,
        footer.center(),
        Align2::CENTER_CENTER,
        "© 2026 RUIIIOVO",
        12.,
        p.subtle,
    );
    if copied {
        ui.ctx().copy_text(version_info());
        app.success(s.t("已复制版本信息", "Version info copied"));
    }
}
