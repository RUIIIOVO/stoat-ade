use super::*;

#[test]
fn locked_keychain_retries_loading_without_enabling_a_listener() {
    use super::super::Language;
    let locked = "Cannot access the system credential store";
    let mut s = Settings {
        language: Language::Chinese,
        ..Settings::default()
    };
    assert!(error_text(locked, &s).contains("解锁后重试"));
    s.language = Language::English;
    assert!(error_text(locked, &s).contains("try again"));
    assert!(can_refresh_devices(locked));
    assert!(!can_refresh_devices(
        "Cannot read the private relay configuration"
    ));
    assert!(!can_refresh_devices(
        "expired: private relay credentials expired"
    ));
}

#[test]
fn scanner_decodes_rendered_modules_at_desktop_scales() {
    let code = format!("stoat://pair/v1/{}", "XA12z_aBw-3Q5".repeat(21));
    let matrix = qr_image(&code).unwrap();
    let n = matrix.width();
    for scale in [2, 3, 5] {
        let mut reader =
            rqrr::PreparedImage::prepare_from_greyscale(n * scale, n * scale, |x, y| {
                matrix[(x / scale, y / scale)].r()
            });
        let grids = reader.detect_grids();
        assert_eq!(grids.len(), 1);
        assert_eq!(grids[0].decode().unwrap().1, code);
    }
}

#[test]
fn device_identity_is_not_derived_from_its_display_name() {
    assert_eq!(suffix("1234567890ABCD"), "7890abcd");
    let s = Settings::default();
    assert_eq!(
        display_name("Laptop\n\u{202e}phone\u{2069}", &s),
        "Laptopphone"
    );
}

#[test]
fn relay_readiness_and_peer_path_are_independent() {
    use super::super::Language;
    use stoat_link::{LinkStatus, RelayStatus};

    let mut settings = Settings {
        language: Language::English,
        ..Settings::default()
    };
    let mut view = View {
        enabled: true,
        relay: true,
        local_available: true,
        relay_status: RelayStatus {
            state: RelayState::Ready,
            node: Some(RelayNode::Us),
        },
        ..View::default()
    };
    let mut phone = Device {
        online: true,
        link: LinkStatus {
            path: LinkPath::Direct,
            node: None,
            rtt_ms: Some(4),
        },
        ..Device::default()
    };
    assert_eq!(access_detail(&view, &settings), "US relay ready");
    assert_eq!(device_status(&phone, &settings), "Direct · 4 ms");
    phone.link = LinkStatus {
        path: LinkPath::Unknown,
        ..Default::default()
    };
    assert_eq!(device_status(&phone, &settings), "Connected");
    settings.language = Language::Chinese;
    phone.link = LinkStatus {
        path: LinkPath::Relay,
        node: Some(RelayNode::Private),
        rtt_ms: Some(135),
    };
    assert_eq!(device_status(&phone, &settings), "自定义中继 · 135 ms");
    view.relay_status = RelayStatus {
        state: RelayState::Degraded,
        node: None,
    };
    assert!(can_pair(&view));
    assert!(access_detail(&view, &settings).contains("仅局域网"));
    view.local_available = false;
    assert!(!can_pair(&view));
    assert!(!access_detail(&view, &settings).contains("局域网"));
    view.enabled = false;
    view.relay_status.state = RelayState::Ready;
    assert!(!can_pair(&view));
    assert!(!access_detail(&view, &settings).contains("已就绪"));
}

#[test]
fn errors_never_echo_unknown_transport_details() {
    use super::super::Language;
    for language in [Language::Chinese, Language::English] {
        let s = Settings {
            language,
            ..Default::default()
        };
        for raw in [
            "bad response with PRIVATE",
            "Keychain error PRIVATE",
            "Access ended, PRIVATE",
        ] {
            assert!(!error_text(raw, &s).contains("PRIVATE"));
        }
    }
}

#[test]
fn visible_mobile_controls_fit_compact_and_wide_settings() {
    use super::super::Language;
    use egui::{CentralPanel, Frame, Pos2, RawInput, Shape, Theme};
    use stoat_link::{LinkStatus, RelayStatus};
    let device = Device {
        name: "Another phone with a very long display name".repeat(2),
        id: "1234567890ACBD".into(),
        online: true,
        link: LinkStatus {
            path: LinkPath::Relay,
            node: Some(RelayNode::Private),
            rtt_ms: Some(178),
        },
        ..Device::default()
    };
    let mut view = View {
        enabled: true,
        local_available: true,
        relay: true,
        relay_status: RelayStatus {
            state: RelayState::Ready,
            node: Some(RelayNode::Us),
        },
        ..Default::default()
    };
    let mut form = RelayForm::default();
    let ctx = Context::default();
    crate::visual::install(&ctx);
    for (width, theme, language) in [
        (478., Theme::Light, Language::English),
        (528., Theme::Dark, Language::Chinese),
        (688., Theme::Light, Language::Chinese),
        (688., Theme::Dark, Language::English),
    ] {
        ctx.set_theme(theme);
        let s = Settings {
            language,
            ..Default::default()
        };
        for mut mode in [Mode::Local, Mode::Internet, Mode::Private] {
            view.enabled = mode != Mode::Private;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1600.))),
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    assert!(!access_controls(ui, &view, &mut mode, &s));
                    if mode == Mode::Private {
                        assert!(!relay::editor(ui, &mut form, &s, true));
                    }
                    assert!(!access_action(ui, &view, mode != Mode::Internet, &s));
                    card(ui, |ui| {
                        assert!(!device_row(ui, &device, &s, 0, &view));
                    });
                    assert!(ui.min_rect().width() <= width);
                });
            });
            let mut seen = false;
            for item in &frame.shapes {
                if let Shape::Text(text) = &item.shape {
                    seen |= text.galley.text() == device_status(&device, &s);
                    assert!(
                        text.pos.x >= -0.5 && text.pos.x + text.galley.size().x <= width + 0.5,
                        "Text overflow at width {width} on {:?}",
                        mode
                    );
                }
            }
            assert!(seen);
        }
    }
}
