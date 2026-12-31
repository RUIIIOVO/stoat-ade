use super::*;
use egui::{Context, Event, FullOutput, OutputCommand, PointerButton, Pos2, RawInput, Shape};

fn frame(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) -> FullOutput {
    ctx.run(
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 1000.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                draw(ui);
            });
        },
    )
}

fn labels(output: &FullOutput) -> impl Iterator<Item = &egui::epaint::TextShape> {
    output.shapes.iter().filter_map(|shape| match &shape.shape {
        Shape::Text(t) => Some(t),
        _ => None,
    })
}

fn click(ctx: &Context, pos: Pos2, draw: impl Fn(&mut Ui)) -> FullOutput {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(ctx, vec![Event::PointerMoved(pos)], &draw);
    frame(ctx, vec![button(true)], &draw);
    frame(ctx, vec![button(false)], draw)
}

#[test]
fn bubbles_fit_short_prompts_and_keep_multiline_leading() {
    let ctx = Context::default();
    frame(&ctx, vec![], |ui| {
        let c = palette(&ctx);
        let right = ui.available_rect_before_wrap().right();
        let short = user(
            ui,
            &"say hi".into(),
            16.,
            c,
            &mut Blocks::default(),
            "Copy message",
        );
        let long = user(
            ui,
            &"some long words ".repeat(16).as_str().into(),
            16.,
            c,
            &mut Blocks::default(),
            "Copy message",
        );
        assert!((short.right() - right).abs() <= 1.);
        assert!((long.right() - right).abs() <= 1.);
        assert!(short.width() < 100.);
        assert!(long.width() <= 0.82 * ui.available_width() + 1.);
        assert!(long.top() > short.bottom());
        assert!(long.height() > short.height() + 20.);
    });
}

#[test]
fn rich_reply_lays_out_heading_table_nested_list_and_fenced_code() {
    let ctx = Context::default();
    crate::visual::install(&ctx);
    let prefs = Settings::default();
    let text = "## 进度\n\n**已完成** `build`\n\n- 外层\n  - 内层\n\n|任务|状态|\n|---|---|\n|打包|完成|\n\n```rust\nlet x = 42;\n```";
    let output = frame(&ctx, vec![], |ui| {
        reply(
            ui,
            &text.into(),
            &prefs,
            palette(&ctx),
            &mut Blocks::default(),
        )
    });
    let label = |s: &str| {
        labels(&output)
            .find(|t| t.galley.text() == s)
            .unwrap_or_else(|| panic!("Missing {s}"))
    };
    assert!(label("进度").galley.job.sections[0].format.font_id.size > prefs.chat_size);
    let prose = &label("已完成 build").galley.job.sections;
    assert_eq!(
        prose[0].format.font_id.family,
        egui::FontFamily::Name("Strong".into())
    );
    assert_eq!(
        prose.last().unwrap().format.font_id.family,
        egui::FontFamily::Monospace
    );
    assert!(label("•  内层").pos.y > label("•  外层").pos.y);
    assert!(label("状态").pos.x > label("任务").pos.x);
    assert_eq!(label("完成").pos.y, label("打包").pos.y);
    assert!(label("打包").pos.y > label("任务").pos.y);
    assert!(label("let x = 42;").pos.y > label("完成").pos.y);
}

#[test]
fn wrapped_link_clicks_only_open_web_urls_and_file_paths_copy() {
    let ctx = Context::default();
    let prefs = Settings::default();
    let draw = |ui: &mut Ui| {
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
            ui.next_widget_position(),
            vec2(120., 800.),
        )));
        reply(
            ui,
            &"[多行链接 test test test test test](https://example.org/a)\n\n[文件](src/a.rs)\n\n[禁用](javascript:void)\n\nhttps://example.org/".into(),
            &prefs,
            palette(&ctx),
            &mut Blocks::default(),
        );
    };
    let output = frame(&ctx, vec![], draw);
    let last_row = |prefix: &str| {
        let link = labels(&output)
            .find(|t| t.galley.text().starts_with(prefix))
            .unwrap();
        let row = link.galley.rows.last().unwrap();
        link.pos + row.rect().center().to_vec2()
    };
    let url = last_row("多行");
    assert!(url.y > 30.);
    for (pos, expected) in [
        (url, "https://example.org/a"),
        (last_row("https:"), "https://example.org/"),
    ] {
        let out = click(&ctx, pos, draw);
        assert!(
            matches!(out.platform_output.commands.as_slice(), [OutputCommand::OpenUrl(link)] if link.url == expected)
        );
    }
    let out = click(&ctx, last_row("文件"), draw);
    assert_eq!(
        out.platform_output.commands,
        [OutputCommand::CopyText("src/a.rs".into())]
    );
    let out = click(&ctx, last_row("禁用"), draw);
    assert!(out.platform_output.commands.is_empty());
}

#[test]
fn reasoning_tool_and_file_toggle_independently() {
    let ctx = Context::default();
    let prefs = Settings::default();
    let entries = [
        Entry::Thinking("检查目录".into()),
        Entry::Tool {
            command: "ls".into(),
            output: "a.rs".into(),
        },
        Entry::File {
            path: "a.rs".into(),
            diff: "@@ -1 +1 @@\n-old\n+new".into(),
        },
    ];
    let draw = |ui: &mut Ui| {
        for (n, entry) in entries.iter().enumerate() {
            detail(
                ui,
                Id::new(n),
                entry,
                &prefs,
                palette(&ctx),
                &mut Blocks::default(),
            );
        }
    };
    let mut output = frame(&ctx, vec![], draw);
    let details = ["检查目录", "ls\n\na.rs", "@@ -1 +1 @@\n-old\n+new"];
    let visible = |out: &FullOutput, s: &str| labels(out).any(|t| t.galley.text() == s);
    for (i, title) in [prefs.t("思考摘要", "Reasoning summary"), "ls", "a.rs"]
        .iter()
        .enumerate()
    {
        let label = labels(&output).find(|t| t.galley.text() == *title).unwrap();
        assert!(!visible(&output, details[i]));
        click(&ctx, label.pos + label.galley.size() * 0.5, draw);
        output = frame(&ctx, vec![], draw);
        for detail in &details[..=i] {
            assert!(visible(&output, detail));
        }
    }
    assert!(visible(&output, "+1−1"));
}

#[test]
fn code_copy_keeps_indentation_and_reply_copy_keeps_markdown() {
    let ctx = Context::default();
    let prefs = Settings::default();
    let text = "Here is the code.\n\n```python\nif True:\n    print('ok')\n```";
    let draw = |ui: &mut Ui| {
        reply(
            ui,
            &text.into(),
            &prefs,
            palette(&ctx),
            &mut Blocks::default(),
        )
    };
    let out = frame(&ctx, vec![], draw);
    let controls: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Mesh(m) => Some(m.calc_bounds().center()),
            _ => None,
        })
        .collect();
    assert_eq!(controls.len(), 2);
    for (pos, wanted) in controls
        .into_iter()
        .zip(["if True:\n    print('ok')\n", text])
    {
        let out = click(&ctx, pos, draw);
        assert_eq!(
            out.platform_output.commands,
            [OutputCommand::CopyText(wanted.to_owned())]
        );
    }
}

#[test]
fn multilingual_message_selection_round_trip() {
    let ctx = Context::default();
    crate::visual::install(&ctx);
    let prefs = Settings::default();
    for &(lang, sample) in crate::visual::languages::SAMPLES {
        for sent in [true, false] {
            let mut selection = Selection::default();
            let bounds = std::cell::Cell::new(Rect::NOTHING);
            let mut draw = |ui: &mut Ui| {
                let viewport = ui.available_rect_before_wrap();
                let mut blocks = Blocks::default();
                let c = palette(&ctx);
                if sent {
                    user(ui, &sample.into(), 16., c, &mut blocks, "Copy message");
                } else {
                    reply(ui, &sample.into(), &prefs, c, &mut blocks);
                }
                bounds.set(blocks.text_bounds());
                blocks.finish(ui, &mut selection, viewport, Id::new("draft"), true);
            };
            frame(&ctx, vec![], &mut draw);
            let rect = bounds.get();
            let from = rect.left_center() + vec2(0.1, 0.);
            let to = rect.right_center() + vec2(2., 0.);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(
                &ctx,
                vec![Event::PointerMoved(from), button(from, true)],
                &mut draw,
            );
            frame(&ctx, vec![Event::PointerMoved(to)], &mut draw);
            frame(&ctx, vec![button(to, false)], &mut draw);
            let copied = frame(&ctx, vec![Event::Copy], &mut draw);
            assert_eq!(
                copied.platform_output.commands,
                [OutputCommand::CopyText(sample.into())],
                "{lang}: sent={sent}"
            );
        }
    }
}

#[test]
fn multilingual_korean_drag_past_viewport() {
    let ctx = Context::default();
    crate::visual::install(&ctx);
    let text = "한글 355명, 中文 325人. Python API.\n두 번째 줄도 선택합니다.\n".repeat(8);
    let sample = text.trim_end();
    let viewport = Rect::from_min_size(Pos2::new(20., 40.), vec2(360., 120.));
    let mut selection = Selection::default();
    let mut draw = |ui: &mut Ui| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(viewport));
        child.set_clip_rect(viewport);
        ScrollArea::vertical()
            .animated(false)
            .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let mut blocks = Blocks::default();
                user(ui, &sample.into(), 16., palette(&ctx), &mut blocks, "Copy");
                ui.add_space(32.);
                blocks.finish(ui, &mut selection, viewport, Id::new("draft"), true);
            });
    };
    let output = frame(&ctx, vec![], &mut draw);
    let start = labels(&output)
        .find(|s| s.galley.text() == sample)
        .unwrap()
        .pos
        + vec2(0.2, 8.);
    let end = viewport.right_bottom() + vec2(0., 48.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(
        &ctx,
        vec![Event::PointerMoved(start), button(start, true)],
        &mut draw,
    );
    frame(&ctx, vec![Event::PointerMoved(end)], &mut draw);
    for _ in 0..80 {
        frame(&ctx, vec![], &mut draw);
    }
    frame(&ctx, vec![button(end, false)], &mut draw);
    let copied = frame(&ctx, vec![Event::Copy], &mut draw);
    assert_eq!(
        copied.platform_output.commands,
        [OutputCommand::CopyText(sample.into())]
    );
}

#[test]
fn project_link_requests_preview_instead_of_opening_an_executable() {
    let ctx = Context::default();
    let prefs = Settings::default();
    let requested = std::cell::RefCell::new(None);
    let root = tempfile::tempdir().unwrap();
    let draw = |ui: &mut Ui| {
        let mut blocks = Blocks::default();
        blocks.root = Some(root.path().into());
        reply(
            ui,
            &"[source](src/main.rs#L12)".into(),
            &prefs,
            palette(&ctx),
            &mut blocks,
        );
        if let Some(preview) = blocks.preview {
            requested.replace(Some(preview));
        }
    };
    let output = frame(&ctx, vec![], draw);
    let label = labels(&output)
        .find(|t| t.galley.text() == "source")
        .unwrap();
    let out = click(&ctx, label.pos + label.galley.rect.center().to_vec2(), draw);
    assert!(out.platform_output.commands.is_empty());
    assert_eq!(&*requested.into_inner().unwrap().source, "src/main.rs#L12");
}

#[test]
fn markdown_image_loads_as_a_clickable_preview() {
    let ctx = Context::default();
    let prefs = Settings::default();
    let requested = std::cell::RefCell::new(None);
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("icon.png"),
        include_bytes!("../../../assets/logo/android/res/mipmap-xhdpi/ic_launcher.png"),
    )
    .unwrap();
    let draw = |ui: &mut Ui| {
        let mut blocks = Blocks::default();
        blocks.root = Some(root.path().to_owned());
        markdown::show(
            ui,
            "![icon](icon.png)",
            16.,
            &prefs,
            palette(&ctx),
            &mut blocks,
        );
        if let Some(request) = blocks.preview {
            requested.replace(Some(request));
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let rect = loop {
        let output = frame(&ctx, vec![], draw);
        if let Some(rect) = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.brush.is_some() => Some(r.rect),
            _ => None,
        }) {
            break rect;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "thumbnail did not render"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let out = click(&ctx, rect.center(), draw);
    assert!(out.platform_output.commands.is_empty());
    assert_eq!(&*requested.into_inner().unwrap().source, "icon.png");
}
