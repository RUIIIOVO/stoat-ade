use super::*;
use stoat_herdr::Permission;

fn labels(mode: Permission, zh: bool) -> (&'static str, &'static str) {
    use Permission::*;
    match (mode, zh) {
        (ReadOnly, true) => ("只读", "只允许查看文件"),
        (WorkspaceWrite, true) => ("工作区可写", "允许修改工作区内的文件"),
        (FullAccess, true) => ("完全访问", "不限制文件和网络访问"),
        (Manual, true) => ("手动确认", "需要授权时询问你"),
        (AcceptEdits, true) => ("接受编辑", "自动批准文件编辑"),
        (Plan, true) => ("计划模式", "先拟定方案，暂不改动代码"),
        (Auto, true) => ("自动模式", "由 Claude 评估操作风险"),
        (DontAsk, true) => ("不询问", "拒绝需要额外授权的操作"),
        (Bypass, true) => ("跳过权限检查", "执行操作前不再请求授权"),
        (ReadOnly, _) => ("Read only", "Allow reading files only"),
        (WorkspaceWrite, _) => ("Workspace write", "Allow edits in the workspace"),
        (FullAccess, _) => ("Full access", "Unrestricted file and network access"),
        (Manual, _) => ("Manual", "Ask before restricted actions"),
        (AcceptEdits, _) => ("Accept edits", "Automatically approve file edits"),
        (Plan, _) => ("Plan mode", "Plan without changing code"),
        (Auto, _) => ("Auto", "Let Claude evaluate action risks"),
        (DontAsk, _) => ("Don't ask", "Deny actions that require approval"),
        (Bypass, _) => ("Bypass permissions", "Skip permission checks"),
    }
}

pub(super) fn control(
    ui: &Ui,
    app: &mut App,
    id: u64,
    bounds: &mut Rect,
    c: Palette,
    enabled: bool,
    current: Option<Permission>,
    reserved: f32,
) {
    let pane = &app.state.panes[&id];
    let modes = Permission::options(pane.kind.id());
    if modes.is_empty() || pane.shell || pane.host != 0 || pane.launch_id.is_none() {
        return;
    }
    let prefs = &app.state.settings;
    let zh = prefs.zh();
    let title = format!("{} {}", pane.kind.name(), prefs.t("权限", "permissions"));
    let name = current.map_or(prefs.t("默认权限", "Default"), |m| labels(m, zh).0);
    let font = FontId::proportional(sp::COMPOSER_TOOL_FONT);
    let width = tool_width(ui, name);
    let compact = bounds.width() < width + reserved + sp::COMPOSER_TOOL_GAP;
    let width = if compact { sp::HIT } else { width };
    let rect = Rect::from_min_size(bounds.min, vec2(width, sp::HIT));
    bounds.min.x += width + sp::COMPOSER_TOOL_GAP;
    let hint = format!("{title} · {name}");
    let button = action(ui, rect, Id::new(("permission", id)), &hint, enabled);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, enabled, &hint));
    let warning = if ui.visuals().dark_mode {
        Color32::from_rgb(255, 188, 130)
    } else {
        Color32::from_rgb(173, 83, 35)
    };
    let mut pick = None;
    if !enabled {
        Popup::close_id(ui.ctx(), Popup::default_response_id(&button));
    }
    if enabled {
        Popup::menu(&button)
            .frame(crate::controls::menu_frame(ui.style(), c.surface))
            .align(egui::RectAlign::TOP_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(sp::MENU_GAP)
            .width(sp::COMPOSER_PERMISSION_WIDTH)
            .show(|ui| {
                ui.set_width(sp::COMPOSER_PERMISSION_WIDTH - 2. * sp::MENU_INSET);
                ui.spacing_mut().item_spacing.y = 0.;
                let (_, heading) = ui.allocate_space(vec2(ui.available_width(), sp::HIT));
                ui.painter().text(
                    heading.left_center() + vec2(sp::OPTION_INSET, 0.),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(sp::COMPOSER_DETAIL_FONT),
                    c.muted,
                );
                ScrollArea::vertical()
                    .max_height(
                        (ui.ctx().content_rect().height()
                            - sp::HIT
                            - 2. * sp::MENU_INSET
                            - sp::GROUP_GAP)
                            .max(2. * sp::COMPOSER_MENU_ROW),
                    )
                    .show(ui, |ui| {
                        let mut list = crate::controls::ChoiceList::new(ui);
                        for (index, &mode) in modes.iter().enumerate() {
                            let (r, row) = ui.allocate_exact_size(
                                vec2(ui.available_width(), sp::COMPOSER_MENU_ROW),
                                Sense::click(),
                            );
                            let (label, detail) = labels(mode, zh);
                            let selected = current == Some(mode);
                            let left = r.left_center() + vec2(sp::OPTION_INSET, 0.);
                            ui.painter().text(
                                left - vec2(0., sp::COMPOSER_MENU_PITCH / 2.),
                                Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(sp::COMPOSER_MENU_FONT),
                                if mode.unrestricted() { warning } else { c.ink },
                            );
                            ui.painter().text(
                                left + vec2(0., sp::COMPOSER_MENU_PITCH / 2.),
                                Align2::LEFT_CENTER,
                                detail,
                                FontId::proportional(sp::COMPOSER_DETAIL_FONT),
                                c.muted,
                            );
                            if selected {
                                icon(
                                    ui.painter(),
                                    r.right_center()
                                        - vec2(sp::OPTION_INSET + sp::MENU_TRAILING / 2., 0.),
                                    "check",
                                    sp::MENU_TRAILING,
                                    c.accent,
                                );
                            }
                            row.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    selected,
                                    label,
                                )
                            });
                            list.add(
                                index,
                                row.on_hover_cursor(egui::CursorIcon::PointingHand),
                                selected,
                            );
                        }
                        pick = list
                            .finish(ui, button.clicked(), c.hover)
                            .map(|index| modes[index]);
                    });
                if pick.is_some() {
                    ui.close();
                    button.request_focus();
                }
            });
    }
    let (_, color) = picker_face(
        ui,
        &button,
        enabled,
        if compact { 0. } else { sp::COMPOSER_TOOL_INSET },
        c,
    );
    let color = if current.is_some_and(Permission::unrestricted) {
        warning
    } else {
        color
    };
    let center = tool_icon_center(rect, compact);
    icon(
        ui.painter(),
        center,
        "shield-check",
        sp::COMPOSER_ICON,
        color,
    );
    if !compact {
        ui.painter().text(
            rect.left_center() + vec2(sp::COMPOSER_TOOL_INSET + sp::COMPOSER_TOOL_LEADING, 0.),
            Align2::LEFT_CENTER,
            name,
            font,
            color,
        );
    }
    if let Some(mode) = pick.filter(|m| Some(*m) != current) {
        app.set_permission(id, mode);
    }
}
