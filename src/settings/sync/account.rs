//! Account-only controls. Opening this settings section never starts OAuth.
use super::{
    super::{Settings, controls::*},
    session::{Notice, Persistence, Session, State, Task, open_browser},
};
use crate::{
    spacing as sp,
    visual::{icon, palette},
};
use egui::{FontId, Rect, RichText, Ui, vec2};
use stoat_link::cloud::{AccountProfile, Error, LINK_URL};

fn methods(profile: &AccountProfile, s: &Settings) -> String {
    let mut methods = Vec::new();
    if profile.providers.iter().any(|p| p == "google") {
        methods.push("Google");
    }
    if profile.providers.iter().any(|p| p == "github") {
        methods.push("GitHub");
    }
    if profile.email_enabled {
        methods.push(s.t("邮箱验证码", "Email code"));
    }
    if methods.is_empty() {
        return s
            .t("暂无可用登录方式", "No available sign-in methods")
            .into();
    }
    methods.join(" · ")
}

fn expiry(profile: &AccountProfile, s: &Settings) -> String {
    let Some(time) = i64::try_from(profile.expires_at)
        .ok()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
    else {
        return s.t("未提供到期时间", "Expiry unavailable").into();
    };
    let time = time.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M");
    if s.zh() {
        format!("登录有效期至 {time}")
    } else {
        format!("Signed in until {time}")
    }
}

// Reserve independent text and action columns even for a very long email.
fn summary(ui: &mut Ui, glyph: &str, title: &str, detail: &str, width: f32) -> Rect {
    let p = palette(ui.ctx());
    let r = row_rect(ui, sp::SETTINGS_ROW + sp::ITEM_GAP);
    let action = right_box(r, width);
    let badge = left_box(r, sp::ROW);
    ui.painter().rect_filled(badge, 9, p.selected);
    icon(ui.painter(), badge.center(), glyph, 20., p.accent);
    let text = Rect::from_min_max(
        r.min + vec2(sp::ROW + sp::ITEM_GAP, 0.),
        r.max - vec2(width + sp::ITEM_GAP, 0.),
    );
    title_detail(ui, text, title, detail);
    action
}

fn note(ui: &mut Ui, message: &str, warning: bool) {
    let p = palette(ui.ctx());
    ui.add_space(sp::CONTROL_GAP);
    ui.add(
        egui::Label::new(RichText::new(message).size(13.).color(if warning {
            p.negative
        } else {
            p.muted
        }))
        .wrap(),
    );
    ui.add_space(sp::ITEM_GAP);
}

fn error_message(error: Error, s: &Settings) -> &'static str {
    match error {
        Error::Conflict => s.t(
            "此登录方式已被使用。请刷新账号，已有账号不会合并。",
            "Sign-in method already in use. Refresh the account. Accounts are never merged.",
        ),
        Error::Missing => s.t("绑定已取消或已过期。", "Link cancelled or expired."),
        Error::Limited => s.t(
            "请求过于频繁，请稍后重试。",
            "Too many requests. Try again later.",
        ),
        Error::Code => s.t(
            "登录已过期或已撤销，请重新登录。",
            "Sign-in expired or was revoked. Sign in again.",
        ),
        Error::Offline => s.t(
            "暂时无法确认账号状态。请联网后刷新账号或重试。",
            "Could not confirm account status. Reconnect and refresh the account or retry.",
        ),
        _ => s.t(
            "无法确认账号信息，请稍后重试。",
            "Could not verify the account. Try again later.",
        ),
    }
}

impl Session {
    pub(super) fn show(&mut self, ui: &mut Ui, s: &Settings, sync_busy: bool) {
        let t = |zh: &'static str, en: &'static str| s.t(zh, en);
        let task = self.task();
        group(ui, t("Stoat 账号", "Stoat account"), |ui| {
            if let Some(op) = task.filter(|_| !matches!(self.state, State::Ready(..))) {
                let title = match op {
                    Task::Restore => t("正在恢复登录…", "Restoring sign-in…"),
                    Task::Logout => t("正在退出登录…", "Signing out…"),
                    Task::Erase => t("正在清除本机登录信息…", "Removing saved sign-in…"),
                    _ => t("正在更新账号…", "Updating account…"),
                };
                let slot = summary(
                    ui,
                    "key-round",
                    title,
                    t("本机工作区仍可使用", "Local workspaces remain available"),
                    sp::HIT,
                );
                ui.place(slot, egui::Spinner::new().size(18.));
                return;
            }
            match &self.state {
                State::Guest => {
                    let action = summary(
                        ui,
                        "key-round",
                        t("未登录", "Signed out"),
                        t(
                            "可使用 Google、GitHub 或邮箱验证码",
                            "Google, GitHub or an email code",
                        ),
                        168.,
                    );
                    if button(
                        ui,
                        action,
                        "account-login",
                        t("登录或注册", "Sign in or register"),
                        true,
                    )
                    .clicked()
                    {
                        self.begin(ui.ctx());
                        return;
                    }
                    let title = t("在此设备上保持登录", "Stay signed in on this device");
                    let r = row(ui, title, false);
                    toggle(ui, r, "account-remember", title, &mut self.remember);
                    note(
                        ui,
                        if self.remember {
                            t(
                                "登录凭据由系统凭据库保管，最长 30 天。",
                                "Your system credential store keeps this sign-in for up to 30 days.",
                            )
                        } else {
                            t(
                                "本次登录仅在应用运行期间保留。",
                                "Sign-in ends when you quit the app.",
                            )
                        },
                        false,
                    );
                }
                State::Browser(login) => {
                    let action = summary(
                        ui,
                        "external-link",
                        t("在浏览器中完成登录", "Finish signing in in your browser"),
                        t(
                            "仅在两端核对码一致时确认",
                            "Confirm only if both codes match",
                        ),
                        92.,
                    );
                    let cancel =
                        button(ui, action, "account-cancel", t("取消", "Cancel"), false).clicked();
                    let r = row_rect(ui, sp::SETTINGS_ROW);
                    ui.painter().text(
                        r.left_center(),
                        egui::Align2::LEFT_CENTER,
                        &login.check,
                        FontId::monospace(22.),
                        palette(ui.ctx()).ink,
                    );
                    if button(
                        ui,
                        right_box(r, 156.),
                        "account-reopen",
                        t("重新打开登录页", "Reopen sign-in"),
                        false,
                    )
                    .clicked()
                    {
                        open_browser(ui.ctx(), &login.url);
                    }
                    if cancel {
                        self.cancel();
                    }
                }
                State::Ready(account, persistence) => {
                    let profile = account.profile();
                    let action = summary(
                        ui,
                        "shield-check",
                        &profile.email_hint,
                        &expiry(profile, s),
                        104.,
                    );
                    let mut leave = false;
                    let mut refresh = false;
                    let mut save = false;
                    let mut provider = None;
                    let linking = self.link.is_some();
                    ui.add_enabled_ui(task.is_none() && !sync_busy, |ui| {
                        leave = button(
                            ui,
                            action,
                            "account-logout",
                            t("退出登录", "Sign out"),
                            false,
                        )
                        .clicked();
                        let r = row(ui, t("登录方式", "Sign-in methods"), false);
                        let reload = right_box(r, 100.);
                        let slot =
                            Rect::from_min_max(r.min + vec2(136., 0.), r.max - vec2(112., 0.));
                        title_detail(ui, slot, &methods(profile, s), "");
                        if !linking {
                            refresh =
                                button(ui, reload, "account-refresh", t("刷新", "Refresh"), false)
                                    .clicked();
                        }
                    });
                    if let Some(link) = &mut self.link {
                        let name = if link.provider() == "github" {
                            "GitHub"
                        } else {
                            "Google"
                        };
                        let r = row(ui, &format!("{} {name}", t("绑定", "Link")), false);
                        if !link.cancelling()
                            && button(
                                ui,
                                right_box(r, 100.),
                                "cancel-link",
                                t("取消", "Cancel"),
                                false,
                            )
                            .clicked()
                        {
                            link.cancel();
                        }
                        if let Some(code) = link.code() {
                            let r = row_rect(ui, sp::SETTINGS_ROW);
                            ui.painter().text(
                                r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                code,
                                FontId::monospace(21.),
                                palette(ui.ctx()).ink,
                            );
                            if button(
                                ui,
                                right_box(r, 156.),
                                "open-link",
                                t("打开绑定页", "Open link page"),
                                true,
                            )
                            .clicked()
                            {
                                open_browser(ui.ctx(), LINK_URL);
                            }
                            note(
                                ui,
                                t(
                                    "在浏览器输入这 10 位绑定码，核对账号并验证原 Stoat 邮箱。请勿分享绑定码。",
                                    "Enter this 10-character code in the browser. Check the account and verify your original Stoat email. Do not share the code.",
                                ),
                                false,
                            );
                        } else {
                            note(
                                ui,
                                if link.cancelling() {
                                    t("正在取消绑定…", "Cancelling…")
                                } else {
                                    t("正在获取绑定码…", "Requesting device code…")
                                },
                                false,
                            );
                        }
                    } else if task.is_none() && !sync_busy && !profile.linkable.is_empty() {
                        let r = row_rect(ui, sp::SETTINGS_ROW);
                        for (key, name, left) in
                            [("google", "Google", true), ("github", "GitHub", false)]
                        {
                            if !profile.linkable.iter().any(|p| p == key) {
                                continue;
                            }
                            let slot = if left || profile.linkable.len() == 1 {
                                left_box(r, 150.)
                            } else {
                                right_box(r, 150.)
                            };
                            if button(
                                ui,
                                slot,
                                ("link", key),
                                &format!("{} {name}", t("绑定", "Link")),
                                false,
                            )
                            .clicked()
                            {
                                provider = Some(key);
                            }
                        }
                        note(
                            ui,
                            t(
                                "登录邮箱不同也可添加。原邮箱和云端设置保持不变。",
                                "You can link a different email. Your original email and settings stay unchanged.",
                            ),
                            false,
                        );
                    }
                    if let Some(op) = task {
                        note(
                            ui,
                            if op == Task::Refresh {
                                t("正在刷新账号信息…", "Refreshing account…")
                            } else {
                                t("正在保存登录信息…", "Saving sign-in…")
                            },
                            false,
                        );
                    } else if !linking && *persistence != Persistence::Remembered {
                        let r = row_rect(ui, sp::SETTINGS_ROW);
                        rule(ui, r, 0.);
                        let label = if *persistence == Persistence::SaveFailed {
                            t(
                                "无法保存登录信息，重启后需重新登录。",
                                "Could not save sign-in. Sign in again after restart.",
                            )
                        } else {
                            t("仅本次登录", "Signed in for this session")
                        };
                        title_detail(
                            ui,
                            Rect::from_min_max(r.min, r.max - vec2(143., 0.)),
                            label,
                            "",
                        );
                        save = button(
                            ui,
                            right_box(r, 132.),
                            "account-save",
                            t("保持登录", "Stay signed in"),
                            false,
                        )
                        .clicked();
                    }
                    if leave {
                        self.logout();
                    } else if refresh {
                        self.refresh();
                    } else if save {
                        self.save();
                    } else if let Some(provider) = provider {
                        self.link_provider(provider);
                    }
                }
                State::Locked => {
                    let action = summary(
                        ui,
                        "key-round",
                        t("无法读取已保存的登录信息", "Saved sign-in unavailable"),
                        t(
                            "请解锁系统凭据库后重试",
                            "Unlock the system credential store and retry",
                        ),
                        108.,
                    );
                    if button(ui, action, "account-unlock", t("重新读取", "Retry"), false).clicked()
                    {
                        self.restore(true);
                    }
                }
                State::Unverified(_, reason) => {
                    let action = summary(
                        ui,
                        "cloud-off",
                        t("未能恢复登录", "Could not restore sign-in"),
                        t(
                            "登录凭据仍在本机，可稍后重试",
                            "Your saved sign-in is still on this device",
                        ),
                        102.,
                    );
                    let retry =
                        button(ui, action, "account-retry", t("重试", "Retry"), false).clicked();
                    note(ui, error_message(*reason, s), true);
                    let r = row_rect(ui, sp::SETTINGS_ROW);
                    if button(
                        ui,
                        right_box(r, 106.),
                        "account-logout",
                        t("退出登录", "Sign out"),
                        false,
                    )
                    .clicked()
                    {
                        self.logout();
                    } else if retry {
                        self.restore(true);
                    }
                }
                State::PendingLogout { durable, error, .. } => {
                    let title = if *durable {
                        t(
                            "本机已退出，正在等待服务器撤销",
                            "Signed out locally. Server revocation pending.",
                        )
                    } else {
                        t("服务器尚未确认退出", "Server sign-out unconfirmed")
                    };
                    let description = if !durable {
                        t(
                            "未能保存撤销请求。请保持应用打开并重试。",
                            "Could not save the revocation. Keep the app open and retry.",
                        )
                    } else if *error == Error::Offline {
                        t(
                            "联网后会自动重试，也可以手动重试。",
                            "Stoat will retry automatically, or you can retry now.",
                        )
                    } else {
                        error_message(*error, s)
                    };
                    let action = summary(ui, "cloud-off", title, description, 96.);
                    if button(ui, action, "account-revoke", t("重试", "Retry"), false).clicked() {
                        self.logout();
                    }
                }
                State::Cleanup | State::InvalidRecord => {
                    let title = if matches!(self.state, State::Cleanup) {
                        t(
                            "已退出，但未能清除本机凭据",
                            "Signed out. Local removal failed.",
                        )
                    } else {
                        t("已保存的登录信息无效", "Invalid saved sign-in")
                    };
                    let action = summary(
                        ui,
                        "key-round",
                        title,
                        t(
                            "仅清除此工作区的登录信息",
                            "Only this workspace’s sign-in is removed",
                        ),
                        128.,
                    );
                    if button(ui, action, "account-erase", t("清除凭据", "Remove"), false).clicked()
                    {
                        self.logout();
                    }
                }
            }
            match self.notice {
                Some(Err(e)) => note(ui, error_message(e, s), true),
                Some(Ok(Notice::Refreshed)) => {
                    note(ui, t("账号信息已刷新。", "Account refreshed."), false)
                }
                Some(Ok(Notice::Linked)) => note(
                    ui,
                    t(
                        "已添加登录方式。账号邮箱和设置保持不变。",
                        "Sign-in method added. Your Stoat email and settings are unchanged.",
                    ),
                    false,
                ),
                None => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Language;
    use egui::{Context, Pos2, RawInput, Rect};

    #[test]
    fn methods_and_expiration_use_the_active_language() {
        let profile = AccountProfile {
            id: "a".repeat(32),
            email_hint: "s***@example.org".into(),
            providers: vec!["github".into(), "google".into()],
            linkable: vec![],
            email_enabled: true,
            expires_at: 1_900_000_000,
        };
        let mut settings = Settings {
            language: Language::Chinese,
            ..Default::default()
        };
        assert_eq!(methods(&profile, &settings), "Google · GitHub · 邮箱验证码");
        assert!(expiry(&profile, &settings).starts_with("登录有效期至 "));
        settings.language = Language::English;
        assert_eq!(methods(&profile, &settings), "Google · GitHub · Email code");
        assert!(expiry(&profile, &settings).starts_with("Signed in until "));
    }

    #[test]
    fn visiting_the_narrow_account_page_does_not_open_a_browser() {
        let ctx = Context::default();
        let mut panel = super::super::SyncUi::default();
        for language in [Language::English, Language::Chinese] {
            let mut settings = Settings {
                language,
                ..Default::default()
            };
            for state in [
                State::Guest,
                State::Locked,
                State::Cleanup,
                State::InvalidRecord,
            ] {
                panel.session.state = state;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(488., 720.))),
                    ..Default::default()
                };
                let frame = ctx.run(input, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.;
                            panel.show(ui, &mut settings);
                            assert!(ui.min_rect().width() <= 488.);
                        });
                });
                assert!(frame.platform_output.commands.is_empty());
                assert!(!frame.shapes.is_empty());
            }
        }
    }
}
