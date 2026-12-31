use crate::dialog::{self, Button, Choice, Size};
use crate::spacing as sp;
mod config;
use super::{Dialog, Host, Settings, controls::*};
use crate::{
    app::App,
    visual::{icon, palette},
};
use config::Catalog;
use egui::{Align2, Context, Rect, TextEdit, Ui, vec2};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) struct Form {
    id: Option<u64>,
    name: String,
    address: String,
    port: String,
    error: Option<&'static str>,
    focus: bool,
}

impl Form {
    fn new(host: Option<&Host>) -> Self {
        Self {
            id: host.map(|h| h.id),
            name: host.map(|h| h.name.clone()).unwrap_or_default(),
            address: host.map(|h| h.address.clone()).unwrap_or_default(),
            port: host.map_or(22, |h| h.port).to_string(),
            error: None,
            focus: true,
        }
    }
    fn changes_target(&self, s: &Settings) -> bool {
        s.hosts.iter().any(|h| {
            Some(h.id) == self.id
                && (h.address != self.address.trim()
                    || integer(&self.port, 1..=u16::MAX) != Some(h.port))
        })
    }
    fn validate(&self, s: &Settings) -> Result<Host, &'static str> {
        let name = self.name.trim();
        let address = self.address.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(s.t("请输入主机名。", "Enter a host name."));
        }
        if s.hosts.iter().any(|h| {
            Some(h.id) != self.id
                && (h.label(s).eq_ignore_ascii_case(name) || h.name.eq_ignore_ascii_case(name))
        }) {
            return Err(s.t("请使用不同的主机名。", "Choose another name."));
        }
        if !valid_target(address) {
            return Err(s.t(
                "请输入 SSH 别名或 user@host，端口单独填写。",
                "Enter an SSH alias or user@host. Use the port field for the port.",
            ));
        }
        let port = integer(&self.port, 1..=u16::MAX)
            .ok_or(s.t("端口范围为 1 到 65535。", "Use a port from 1 to 65535."))?;
        let previous = s
            .hosts
            .iter()
            .find(|h| Some(h.id) == self.id && h.id != 0 && h.address == address && h.port == port);
        let id = previous.map_or_else(
            || {
                let mut candidate = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros() as u64;
                while candidate == 0 || s.hosts.iter().any(|h| h.id == candidate) {
                    candidate = candidate.wrapping_add(1);
                }
                candidate
            },
            |h| h.id,
        );
        Ok(Host {
            id,
            name: name.to_owned(),
            address: address.to_owned(),
            port,
            agent: previous.and_then(|h| h.agent),
        })
    }
}

// The port is validated separately. Keep flags, shell syntax, passwords and
// URL schemes out of the SSH destination passed to the daemon.
fn valid_target(target: &str) -> bool {
    let component = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let host = if let Some((user, host)) = target.split_once('@') {
        if !component(user) {
            return false;
        }
        host
    } else {
        target
    };
    component(host)
        || host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|v| v.parse::<std::net::Ipv6Addr>().is_ok())
}

pub(super) struct ImportHosts {
    catalog: Catalog,
    selected: std::collections::HashSet<String>,
    query: String,
    focus: bool,
}

impl ImportHosts {
    fn open() -> Self {
        Self {
            catalog: Catalog::load(),
            selected: Default::default(),
            query: String::new(),
            focus: true,
        }
    }

    fn saved(s: &Settings, alias: &str) -> bool {
        s.hosts
            .iter()
            .any(|host| host.id != 0 && host.port == 22 && host.address.eq_ignore_ascii_case(alias))
    }

    fn commit(&self, s: &mut Settings) {
        // Keep the file order, regardless of selection order or search filter.
        for alias in &self.catalog.aliases {
            if !self.selected.contains(alias) || Self::saved(s, alias) {
                continue;
            }
            let mut form = Form::new(None);
            form.address = alias.clone();
            form.name = alias.clone();
            let mut suffix = 2;
            while s.hosts.iter().any(|h| {
                h.name.eq_ignore_ascii_case(&form.name)
                    || h.label(s).eq_ignore_ascii_case(&form.name)
            }) {
                form.name = format!("{alias} ({suffix})");
                suffix += 1;
            }
            if let Ok(host) = form.validate(s) {
                s.hosts.push(host);
            }
        }
    }
}

pub(super) fn import_dialog(ctx: &Context, app: &mut App, selection: &mut ImportHosts) -> bool {
    let s = &app.state.settings;
    let mut confirm = false;
    let mut manual = false;
    let close = dialog::form(
        ctx,
        "choose-ssh-hosts",
        Size::Wide,
        s.t("导入 SSH 主机", "Import SSH hosts"),
        |ui| {
            let p = palette(ui.ctx());
            let search = row_rect(ui, sp::DIALOG_FIELD);
            let input = search_field(
                ui,
                search,
                &mut selection.query,
                s.t("搜索 SSH 别名", "Search SSH aliases"),
            );
            if selection.focus {
                input.request_focus();
                selection.focus = false;
            }
            ui.add_space(sp::ITEM_GAP);
            let heading_row = row_rect(ui, 24.);
            heading(
                ui,
                heading_row,
                s.t("本机 SSH 配置", "Local SSH configuration"),
                13.,
            );
            ui.add_space(sp::DETAIL_GAP);
            let query = selection.query.trim().to_lowercase();
            let aliases = selection
                .catalog
                .aliases
                .iter()
                .filter(|a| a.to_lowercase().contains(&query))
                .collect::<Vec<_>>();
            let available = (ctx.content_rect().height()
                - if selection.catalog.unreadable {
                    280.
                } else {
                    240.
                })
            .clamp(80., 320.);
            // Keep the search box stable while filtering, even when nothing matches.
            let pitch = sp::ROW + sp::LIST_ROW_GAP;
            let capacity = (available / pitch).floor();
            let height = (selection.catalog.aliases.len().max(2) as f32).min(capacity) * pitch;
            egui::ScrollArea::vertical()
                .id_salt("ssh-choices")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if aliases.is_empty() {
                        let msg = if selection.catalog.aliases.is_empty() {
                            s.t(
                                "未找到 SSH 别名，可手动添加主机。",
                                "No SSH aliases found. Add a host manually.",
                            )
                        } else {
                            s.t("没有匹配的 SSH 别名", "No matching SSH aliases")
                        };
                        let r = row_rect(ui, height);
                        text(ui, r.center(), Align2::CENTER_CENTER, msg, 14., p.muted);
                    }
                    for alias in aliases {
                        let row = row_rect(ui, pitch);
                        if !ui.is_rect_visible(row) {
                            continue;
                        }
                        let saved = ImportHosts::saved(s, alias);
                        let selected = selection.selected.contains(alias);
                        let mut hover = 0.;
                        if !saved {
                            let response = hit(ui, row, ("ssh-choice", alias), alias);
                            hover = crate::visual::hover(&response);
                            if response.clicked() {
                                if selected {
                                    selection.selected.remove(alias);
                                } else {
                                    selection.selected.insert(alias.clone());
                                }
                                ui.ctx().request_repaint();
                            }
                        }
                        ui.painter().rect_filled(
                            crate::visual::list_highlight(row),
                            sp::RADIUS,
                            if selected {
                                p.selected
                            } else {
                                p.hover.gamma_multiply(hover)
                            },
                        );
                        let mark = Rect::from_center_size(
                            row.left_center() + vec2(sp::ROW_INSET + 8., 0.),
                            vec2(16., 16.),
                        );
                        if selected || saved {
                            ui.painter().rect_filled(
                                mark,
                                4,
                                if saved { p.outline } else { p.primary },
                            );
                            icon(
                                ui.painter(),
                                mark.center(),
                                "check",
                                14.,
                                if saved { p.muted } else { p.on_primary },
                            );
                        } else {
                            ui.painter().rect_stroke(
                                mark,
                                4,
                                (1., p.outline),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let right = row.right() - sp::ROW_INSET;
                        let end = if saved {
                            text(
                                ui,
                                egui::pos2(right, row.center().y),
                                Align2::RIGHT_CENTER,
                                s.t("已添加", "Added"),
                                12.,
                                p.muted,
                            )
                            .left()
                                - sp::ITEM_GAP
                        } else {
                            right
                        };
                        title_detail(
                            ui,
                            Rect::from_min_max(
                                egui::pos2(mark.right() + sp::ITEM_GAP, row.top()),
                                egui::pos2(end, row.bottom()),
                            ),
                            alias,
                            "",
                        );
                    }
                });
            if selection.catalog.unreadable {
                ui.add_space(sp::CONTROL_GAP);
                ui.label(
                    egui::RichText::new(s.t(
                        "部分 SSH 配置无法读取，请检查文件权限。",
                        "Some SSH configuration files are unreadable.",
                    ))
                    .color(p.muted),
                );
            }
            let count = selection.selected.len();
            let caption = if count == 0 {
                s.t("导入主机", "Import hosts").to_owned()
            } else if s.zh() {
                format!("导入 {count} 项")
            } else {
                format!("Import ({count})")
            };
            let choice = dialog::footer(
                ui,
                Some(Button::link(s.t("手动添加", "Add manually")).icon("plus")),
                s.t("取消", "Cancel"),
                Button::primary(&caption).enabled(count > 0),
            );
            manual = choice == Some(Choice::Extra);
            confirm = choice == Some(Choice::Accept);
            choice.is_some()
        },
    );
    if manual {
        app.settings_ui.dialog = Some(Dialog::Host(Form::new(None)));
    } else if confirm {
        selection.commit(&mut app.state.settings);
    }
    close
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let p = palette(ui.ctx());
    let s = &app.state.settings;
    let toolbar = row_rect(ui, sp::ROW);
    heading(ui, toolbar, s.t("已添加的主机", "Saved hosts"), 13.);
    let add = right_box(toolbar, 108.);
    let name = s.t("添加主机", "Add host");
    let response = hit(ui, add, "add-host", name);
    let color = p
        .muted
        .lerp_to_gamma(p.accent, crate::visual::hover(&response));
    ui.painter()
        .rect_filled(add, 8, crate::visual::tint(&response, p.hover));
    icon(
        ui.painter(),
        add.left_center() + vec2(sp::ROW_INSET + 8., 0.),
        "plus",
        16.,
        color,
    );
    text(
        ui,
        add.left_center() + vec2(sp::ROW_INSET + 16. + sp::CONTROL_GAP, 0.),
        Align2::LEFT_CENTER,
        name,
        14.,
        color,
    );
    if response.clicked() {
        app.settings_ui.dialog = Some(Dialog::ImportHosts(ImportHosts::open()));
    }
    ui.add_space(sp::CONTROL_GAP);
    card(ui, |ui| {
        if app.state.settings.hosts.len() == 1 {
            let r = row_rect(ui, sp::SETTINGS_ROW);
            text(
                ui,
                r.left_center(),
                Align2::LEFT_CENTER,
                app.state
                    .settings
                    .t("尚未添加远程主机", "No remote hosts added yet"),
                14.,
                p.muted,
            );
        }
        for index in 1..app.state.settings.hosts.len() {
            let s = &app.state.settings;
            let h = &s.hosts[index];
            let id = h.id;
            let online = app.online(id);
            let row = row_rect(ui, 64.);
            if index > 1 {
                rule(ui, row, 32.);
            }
            icon(
                ui.painter(),
                row.left_center() + vec2(10., 0.),
                if online { "monitor" } else { "cloud-off" },
                20.,
                p.muted,
            );
            let address = if h.port == 22 {
                h.address.clone()
            } else {
                format!("{}:{}", h.address, h.port)
            };
            let menu = icon_button(
                ui,
                right_box(row, 32.),
                ("host-menu", id),
                "more-horizontal",
                s.t("管理主机", "Host actions"),
                true,
            );
            let connect_box =
                right_box(row, if s.zh() { 64. } else { 112. }).translate(vec2(-40., 0.));
            let label = if online {
                s.t("断开", "Disconnect")
            } else {
                s.t("连接", "Connect")
            };
            let connect = button(ui, connect_box, ("connect", id), label, false);
            let status = if online {
                s.t("已连接", "Connected")
            } else {
                s.t("已断开", "Disconnected")
            };
            let left = if row.width() > 448. {
                text(
                    ui,
                    connect_box.left_center() - vec2(20., 0.),
                    Align2::RIGHT_CENTER,
                    status,
                    12.,
                    p.muted,
                )
                .left()
            } else {
                connect_box.left()
            };
            let labels = Rect::from_min_max(
                row.min + vec2(32., 0.),
                egui::pos2(left - 12., row.bottom()),
            );
            title_detail(ui, labels, &h.name, &address);
            let mut action = None;
            popup(ui, &menu, 216., |ui| {
                for (index, (glyph, label, enabled)) in [
                    ("folder-plus", s.t("打开目录", "Open directory"), online),
                    ("pencil", s.t("编辑", "Edit"), true),
                    ("trash", s.t("移除主机", "Remove host"), true),
                ]
                .into_iter()
                .enumerate()
                {
                    if index == 2 {
                        let divider = row_rect(ui, sp::CONTROL_GAP);
                        ui.painter()
                            .hline(divider.x_range(), divider.center().y, (1., p.line));
                    }
                    let r = row_rect(ui, sp::MENU_ROW);
                    if enabled {
                        let item = hit(ui, r, (id, index), label);
                        ui.painter().rect_filled(
                            crate::visual::list_highlight(r),
                            sp::RADIUS,
                            crate::visual::tint(&item, p.surface),
                        );
                        if item.clicked() {
                            action = Some(index);
                            ui.close();
                        }
                    }
                    let color = if !enabled {
                        p.subtle
                    } else if index == 2 {
                        p.negative
                    } else {
                        p.ink
                    };
                    icon(
                        ui.painter(),
                        r.left_center() + vec2(sp::OPTION_INSET + sp::SESSION_MENU_ICON / 2., 0.),
                        glyph,
                        sp::SESSION_MENU_ICON,
                        color,
                    );
                    text(
                        ui,
                        r.left_center()
                            + vec2(sp::OPTION_INSET + sp::SESSION_MENU_ICON + sp::ITEM_GAP, 0.),
                        Align2::LEFT_CENTER,
                        label,
                        14.,
                        color,
                    );
                }
            });
            match action {
                Some(0) => app.open_space(id),
                Some(1) => app.settings_ui.dialog = Some(Dialog::Host(Form::new(Some(h)))),
                Some(2) => app.settings_ui.dialog = Some(Dialog::Remove(id)),
                _ if connect.clicked() => {
                    if online {
                        app.disconnect(id);
                    } else {
                        app.reconnect(id);
                    }
                }
                _ => {}
            }
        }
    });
}

fn input(
    ui: &mut Ui,
    label: &str,
    placeholder: &str,
    value: &mut String,
    limit: usize,
    focus: bool,
) -> bool {
    dialog::label(ui, label);
    let (resp, _) = dialog::input(
        ui,
        TextEdit::singleline(value)
            .hint_text(placeholder)
            .char_limit(limit),
        None,
    );
    if focus {
        resp.request_focus();
    }
    resp.changed()
}

pub(super) fn edit(ctx: &Context, app: &mut App, form: &mut Form) -> bool {
    let s = &app.state.settings;
    let title = if form.id.is_some() {
        s.t("编辑主机", "Edit host")
    } else {
        s.t("添加主机", "Add host")
    };
    let mut result = None;
    let close = dialog::form(ctx, "ssh-host", Size::Standard, title, |ui| {
        let mut changed = input(
            ui,
            s.t("名称", "Name"),
            "Mac mini",
            &mut form.name,
            40,
            form.focus,
        );
        form.focus = false;
        ui.add_space(sp::BLOCK_GAP);
        let space = ui.available_width();
        let port_width = 80.;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(space - port_width - sp::CONTROL_GAP, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    changed |= input(
                        ui,
                        s.t("SSH 地址", "SSH address"),
                        "user@host",
                        &mut form.address,
                        320,
                        false,
                    );
                },
            );
            ui.allocate_ui_with_layout(
                vec2(port_width, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    dialog::label(ui, s.t("端口", "Port"));
                    changed |= integer_field(
                        ui,
                        &mut form.port,
                        "22",
                        s.t("端口范围为 1 到 65535。", "Use a port from 1 to 65535."),
                        1..=u64::from(u16::MAX),
                        false,
                    )
                    .changed();
                },
            );
        });
        if changed {
            form.error = None;
        }
        let changes_target = form.changes_target(s);
        let warning = changes_target.then(|| {
            s.t(
                "更改地址或端口会清除旧主机的本地目录、会话、草稿和相关待处理消息。",
                "Replacing this host clears its local folders, sessions, drafts and pending messages.",
            )
        });
        if let Some(message) = form.error.or(warning) {
            ui.add_space(sp::CONTROL_GAP);
            ui.label(
                egui::RichText::new(message)
                    .size(13.)
                    .color(palette(ctx).negative),
            );
        }
        let save = if changes_target {
            Button::danger(s.t("更换主机", "Replace host"))
        } else if form.id.is_some() {
            Button::primary(s.t("保存", "Save"))
        } else {
            Button::primary(s.t("添加主机", "Add host")).icon("plus")
        };
        match dialog::actions(ui, s.t("取消", "Cancel"), save) {
            Some(false) => true,
            Some(true) => match form.validate(s) {
                Ok(host) => {
                    result = Some(host);
                    true
                }
                Err(msg) => {
                    form.error = Some(msg);
                    false
                }
            },
            None => false,
        }
    });
    if let Some(host) = result {
        let id = host.id;
        if let Some(h) = app.state.settings.hosts.iter_mut().find(|h| h.id == id) {
            *h = host;
        } else {
            if let Some(previous) = form.id {
                app.remove_host(previous);
            }
            app.state.settings.hosts.push(host);
            app.settings_ui.open_when_connected = Some(id);
            app.reconnect(id);
        }
    }
    close
}

pub(super) fn remove(ctx: &Context, app: &mut App, id: u64) -> bool {
    let s = &app.state.settings;
    let Some(host) = s.hosts.iter().find(|h| h.id == id && id != 0) else {
        return true;
    };
    let title = if s.zh() {
        format!("移除主机「{}」？", host.name)
    } else {
        format!("Remove host “{}”?", host.name)
    };
    let decision = dialog::confirm(
        ctx,
        ("remove-host", id),
        Size::Standard,
        &title,
        s.t("取消", "Cancel"),
        Button::danger(s.t("移除主机", "Remove host")).icon("trash"),
        |ui| {
            let impact = s.t(
                "将从本机移除这台主机的目录、会话、草稿和相关待处理消息。",
                "This removes the local folders, sessions, drafts and pending messages for this host.",
            );
            dialog::paragraph(ui, impact, palette(ctx).ink);
        },
    );
    if decision == Some(true) {
        app.remove_host(id);
    }
    decision.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_keep_credentials_and_flags_out_of_the_destination() {
        for address in ["build.local", "dev@build.local", "example@[::1]"] {
            assert!(valid_target(address), "{address}");
        }
        for address in [
            "",
            "dev@",
            "@host",
            "-p",
            "dev@-p",
            "dev@host:42",
            "dev:password@host",
            "ssh://host",
            "host extra",
            "host\n",
            "dev@@host",
        ] {
            assert!(!valid_target(address), "{address}");
        }
    }

    #[test]
    fn renaming_keeps_identity_but_changing_destination_does_not() {
        let mut s = Settings::default();
        let mut form = Form::new(None);
        form.name = "Builder".into();
        form.address = "dev@build".into();
        for invalid in ["0", "65536", "-1", ""] {
            form.port = invalid.into();
            assert!(form.validate(&s).is_err());
        }
        form.port = "22".into();
        let host = form.validate(&s).unwrap();
        let mut edit = Form::new(Some(&host));
        let previous = host.id;
        s.hosts.push(host);
        assert!(form.validate(&s).is_err());
        edit.name = "New name".into();
        assert_eq!(edit.validate(&s).unwrap().id, previous);
        edit.port = "2222".into();
        assert!(edit.changes_target(&s));
        assert_ne!(edit.validate(&s).unwrap().id, previous);
    }
}
