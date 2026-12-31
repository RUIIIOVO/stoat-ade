//! Read the same notices we ship. Only load them when the reader opens,
//! and only lay out the selected document, never the entire dependency list.
use super::{Settings, controls::*, sp};
use crate::{
    dialog,
    visual::{self, icon, palette},
};
use egui::{Context, Id, Label, RichText, ScrollArea, Ui, vec2};
use std::{env, fs, path::PathBuf};

struct Document {
    title: String,
    source: String,
    body: String,
}

impl Document {
    fn new(title: &str, source: &str, body: &str) -> Self {
        Self {
            title: title.into(),
            source: source.into(),
            body: body.trim().into(),
        }
    }
}

pub(super) struct Reader {
    docs: Vec<Document>,
    selected: Option<usize>,
    query: String,
    incomplete: bool,
}

fn bundle() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?;
    #[cfg(target_os = "macos")]
    let dir = dir.parent()?.join("Resources");
    Some(dir.join("Licenses"))
}

fn add_rust(docs: &mut Vec<Document>, file: &str) {
    // scripts/package.py prefixes each package with its version, SPDX
    // expression and crates.io URL. Keep the header in the original notice.
    let mut start = 0;
    let mut previous = None;
    for line in file.split_inclusive('\n') {
        if let Some((name, rest)) = line.split_once(" | ")
            && let Some((license, _)) = rest.split_once(" | https://crates.io/crates/")
        {
            if let Some((offset, title, source)) = previous {
                docs.push(Document::new(title, source, &file[offset..start]));
            }
            previous = Some((start, name, license));
        }
        start += line.len();
    }
    if let Some((offset, title, source)) = previous {
        docs.push(Document::new(title, source, &file[offset..]));
    } else {
        docs.push(Document::new("Rust", "", file));
    }
}

impl Reader {
    pub(super) fn stoat() -> Self {
        Self {
            docs: vec![Document::new("Stoat", "MIT", include_str!("../../LICENSE"))],
            selected: Some(0),
            query: String::new(),
            incomplete: false,
        }
    }

    pub(super) fn third_party() -> Self {
        let mut docs = Vec::new();
        let dir = bundle();
        let read = |file: &str| fs::read_to_string(dir.as_ref()?.join(file)).ok();
        let core = read("herdr-core/LICENSE");
        let notices = read("herdr-core/THIRD-PARTY-NOTICES");
        let rust = read("Rust.txt");
        let incomplete = core.is_none() || notices.is_none() || rust.is_none();
        if let Some(core) = core {
            docs.push(Document::new("Herdr Core", "Apache-2.0", &core));
        }
        for (name, license, body) in [
            (
                "JetBrains Mono",
                "SIL OFL 1.1",
                include_str!("../../design/assets/LICENSE-JetBrainsMono.txt"),
            ),
            (
                "Agents.md",
                "MIT",
                include_str!("../../design/assets/LICENSE-AgentsMD.txt"),
            ),
            (
                "Kubai Icons",
                "MIT",
                include_str!("../../design/assets/LICENSE-Kubai.txt"),
            ),
            (
                "LobeHub",
                "MIT",
                include_str!("../../design/assets/LICENSE-LobeHub.txt"),
            ),
            (
                "Pi",
                "MIT",
                include_str!("../../design/assets/LICENSE-Pi.txt"),
            ),
        ] {
            docs.push(Document::new(name, license, body));
        }
        if let Some(file) = rust {
            add_rust(&mut docs, &file);
        }
        if let Some(file) = notices {
            let mut entries = file.split("\n==== ");
            let intro = entries.next().unwrap_or_default();
            docs.push(Document::new("Herdr Core", "Third-party notices", intro));
            for entry in entries {
                let title = entry.lines().next().unwrap_or_default();
                docs.push(Document::new(title, "Herdr Core", entry));
            }
        }
        Self {
            docs,
            selected: None,
            query: String::new(),
            incomplete,
        }
    }

    fn list(&mut self, ui: &mut Ui, s: &Settings) {
        let p = palette(ui.ctx());
        let bar = row_rect(ui, sp::FORM_HEIGHT);
        let search = search_field(
            ui,
            bar,
            &mut self.query,
            s.t("搜索组件或许可证", "Search components or licenses"),
        );
        ui.add_space(sp::CONTROL_GAP);
        if self.incomplete {
            dialog::detail(
                ui,
                s.t(
                    "部分许可文件不可用，仅显示已加载的内容。",
                    "Some notices are unavailable. Showing loaded licenses only.",
                ),
            );
            ui.add_space(sp::CONTROL_GAP);
        }
        let query = self.query.trim().to_lowercase();
        let found: Vec<_> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, doc)| {
                query.is_empty()
                    || doc.title.to_lowercase().contains(&query)
                    || doc.source.to_lowercase().contains(&query)
            })
            .collect();
        if found.is_empty() {
            dialog::detail(ui, s.t("没有匹配的组件", "No matching components"));
            return;
        }
        let mut area = ScrollArea::vertical()
            .id_salt("license-list")
            .auto_shrink([false, false]);
        if search.changed() {
            area = area.vertical_scroll_offset(0.);
        }
        area.show_rows(ui, sp::SETTINGS_ROW, found.len(), |ui, range| {
            for index in range {
                let (id, doc) = found[index];
                let area = row_rect(ui, sp::SETTINGS_ROW);
                let resp = hit(ui, area, ("component", id), &doc.title);
                let hover = visual::hover(&resp);
                ui.painter()
                    .rect_filled(area, sp::RADIUS, p.hover.gamma_multiply(hover));
                let mut content = area.shrink2(vec2(sp::ITEM_GAP, 0.));
                icon(
                    ui.painter(),
                    content.right_center() - vec2(8., 0.),
                    "chevron-right",
                    16.,
                    p.muted,
                );
                content.max.x -= sp::HIT;
                title_detail(ui, content, &doc.title, &doc.source);
                if resp.clicked() {
                    self.selected = Some(id);
                    ui.ctx().request_repaint();
                }
            }
        });
    }

    pub(super) fn show(&mut self, ctx: &Context, s: &Settings) -> bool {
        let inset = sp::DIALOG_INSET;
        let size = ctx
            .content_rect()
            .shrink(sp::GUTTER)
            .size()
            .min(vec2(sp::SETTINGS_WIDTH, sp::PICKER_HEIGHT))
            - vec2(2. * inset, 2. * inset);
        let single = self.docs.len() == 1;
        let modal = dialog::overlay(ctx, Id::new(("licenses", single)), inset).show(ctx, |ui| {
            ui.set_width(size.x);
            ui.set_height(size.y);
            ui.spacing_mut().item_spacing.y = 0.;
            let header = row_rect(ui, sp::HIT);
            let mut title = header;
            let close = icon_button(
                ui,
                right_box(header, sp::HIT),
                "dismiss-licenses",
                "x",
                s.t("关闭", "Close"),
                true,
            );
            title.max.x -= sp::HIT + sp::CONTROL_GAP;
            if !single && self.selected.is_some() {
                let back = icon_button(
                    ui,
                    left_box(header, sp::HIT),
                    "license-back",
                    "arrow-left",
                    s.t("返回", "Back"),
                    true,
                );
                if back.clicked()
                    || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    self.selected = None;
                    ctx.request_repaint();
                } else {
                    title.min.x += sp::HIT + sp::CONTROL_GAP;
                }
            }
            let name = if single {
                s.t("Stoat 许可证", "Stoat license")
            } else {
                s.t("第三方许可", "Third-party licenses")
            };
            heading(ui, title, name, 16.);
            ui.add_space(sp::BLOCK_GAP);
            if let Some(index) = self.selected {
                let doc = &self.docs[index];
                ScrollArea::vertical()
                    .id_salt(("license-text", index))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !single {
                            dialog::title(ui, &doc.title);
                            ui.add_space(sp::ITEM_GAP);
                        }
                        ui.add(
                            Label::new(
                                RichText::new(&doc.body)
                                    .size(14.)
                                    .line_height(Some(22.))
                                    .color(palette(ctx).ink),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    });
            } else {
                self.list(ui, s);
            }
            close.clicked()
        });
        modal.inner || modal.should_close()
    }
}
