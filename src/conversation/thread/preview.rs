//! Local-only previews. Never run a linked file or download an image from
//! a URL embedded in a transcript. Resolve symlinks before reading.
use super::{Blocks, Settings};
use crate::{controls, dialog, spacing as sp};
use base64::{Engine, engine::general_purpose::STANDARD};
use egui::{Context, Id, TextureHandle, Ui, Vec2};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, OnceLock, Weak, mpsc},
};

const MAX_BYTES: usize = 12 * 1024 * 1024;
const TEXT_BYTES: usize = 128 * 1024;

#[derive(Clone)]
pub(crate) struct Preview {
    pub root: PathBuf,
    pub source: Arc<str>,
    pub native: bool,
}

enum Content {
    Image(TextureHandle, Option<Arc<egui::ColorImage>>),
    Text(String, bool),
    Unavailable,
}
type Slot = OnceLock<Content>;
type Cache = egui::cache::FramePublisher<Id, Arc<Slot>>;

struct Job {
    preview: Preview,
    thumbnail: bool,
    ctx: Context,
    slot: Weak<Slot>,
}
static QUEUE: LazyLock<mpsc::SyncSender<Job>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::sync_channel::<Job>(16);
    std::thread::Builder::new()
        .name("stoat-preview".into())
        .spawn(move || {
            for job in rx {
                if let Some(slot) = job.slot.upgrade() {
                    let value =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.load()))
                            .ok()
                            .flatten();
                    let _ = slot.set(value.unwrap_or(Content::Unavailable));
                    job.ctx.request_repaint();
                }
            }
        })
        .expect("start preview loader");
    tx
});

fn local_path(root: &Path, source: &str, native: bool) -> Option<PathBuf> {
    if !root.is_absolute()
        || source.is_empty()
        || source.len() > 8192
        || source.chars().any(char::is_control)
    {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let path = if source.starts_with("file:///") {
        url::Url::parse(source).ok()?.to_file_path().ok()?
    } else {
        let name = source
            .split_once("#L")
            .filter(|(_, line)| line.starts_with(|c: char| c.is_ascii_digit()))
            .map_or(source, |(p, _)| p);
        let name = name
            .rsplit_once(':')
            .filter(|(_, n)| n.parse::<u32>().is_ok())
            .map_or(name, |(p, _)| p);
        let name = percent_encoding::percent_decode_str(name)
            .decode_utf8()
            .ok()?;
        if name.starts_with("//") || name.starts_with("\\\\") || name.contains("://") {
            return None;
        }
        root.join(name.as_ref())
    };
    let path = path.canonicalize().ok()?;
    // Native attachment records can reference Codex's own clipboard images.
    let clipboard = native
        && path.file_name()?.to_str()?.starts_with("codex-clipboard-")
        && path.starts_with(std::env::temp_dir().canonicalize().ok()?);
    if !clipboard && !path.starts_with(root) {
        return None;
    }
    path.is_file().then_some(path)
}

fn raster(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp"
        )
    })
}

fn decode(bytes: &[u8], max: u32) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10000);
    limits.max_image_height = Some(10000);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?;
    if img.width().max(img.height()) > max {
        img = img.thumbnail(max, max);
    }
    let rgba = img.into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        &rgba,
    ))
}

impl Job {
    fn load(&self) -> Option<Content> {
        let source = &*self.preview.source;
        let bytes = if source.starts_with("data:image/") {
            let (mime, b64) = source.split_once(";base64,")?;
            if !matches!(
                mime,
                "data:image/png" | "data:image/jpeg" | "data:image/gif" | "data:image/webp"
            ) || b64.len() > MAX_BYTES * 4 / 3
            {
                return None;
            }
            STANDARD.decode(b64).ok()?
        } else {
            let path = local_path(&self.preview.root, source, self.preview.native)?;
            let image = raster(&path);
            if !image && (self.thumbnail || self.preview.native) {
                return None;
            }
            let file = std::fs::File::open(&path).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || (image && meta.len() > MAX_BYTES as u64) {
                return None;
            }
            let mut bytes = Vec::new();
            let max = if image { MAX_BYTES } else { TEXT_BYTES };
            file.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
            if !image {
                if bytes.contains(&0) {
                    return None;
                }
                let truncated = bytes.len() > TEXT_BYTES;
                bytes.truncate(TEXT_BYTES);
                let text = match std::str::from_utf8(&bytes) {
                    Ok(text) => text,
                    Err(e) if truncated && e.error_len().is_none() => {
                        std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
                    }
                    Err(_) => return None,
                };
                return Some(Content::Text(text.to_owned(), truncated));
            }
            bytes
        };
        if bytes.len() > MAX_BYTES {
            return None;
        }
        let image = decode(&bytes, if self.thumbnail { 640 } else { 2048 })?;
        let image = Arc::new(image);
        let texture =
            self.ctx
                .load_texture("file-preview", image.clone(), egui::TextureOptions::LINEAR);
        let clipboard = (!self.thumbnail && source.starts_with("data:image/")).then_some(image);
        Some(Content::Image(texture, clipboard))
    }
}

// Align the visible faces to the content edges. The extra hit area
// extends into the surrounding padding instead of adding another inset.
fn header_boxes(header: egui::Rect) -> (egui::Rect, egui::Rect, egui::Rect) {
    let half = sp::ACTION_FACE / 2.;
    let close = egui::Rect::from_center_size(
        header.right_center() - egui::vec2(half, 0.),
        Vec2::splat(sp::HIT),
    );
    let copy = close.translate(-egui::vec2(sp::ACTION_FACE + sp::PREVIEW_ACTION_GAP, 0.));
    let mut label = header;
    label.max.x = copy.center().x - half - sp::PREVIEW_TITLE_GAP;
    (label, copy, close)
}

impl Preview {
    fn slot(&self, ctx: &Context, thumbnail: bool) -> Arc<Slot> {
        let key = Id::new((
            "file-preview",
            &self.root,
            &self.source,
            self.native,
            thumbnail,
        ));
        ctx.memory_mut(|m| {
            let cache = m.caches.cache::<Cache>();
            let slot = if let Some(slot) = cache.get(&key) {
                slot.clone()
            } else {
                let slot = Arc::new(Slot::new());
                if QUEUE
                    .try_send(Job {
                        preview: self.clone(),
                        thumbnail,
                        ctx: ctx.clone(),
                        slot: Arc::downgrade(&slot),
                    })
                    .is_err()
                {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return slot;
                }
                slot
            };
            cache.set(key, slot.clone());
            slot
        })
    }
    pub(crate) fn show(&self, ctx: &Context, prefs: &Settings) -> bool {
        let slot = self.slot(ctx, false);
        let data = self.source.starts_with("data:image/");
        let title = if data {
            prefs.t("图片预览", "Image preview")
        } else {
            self.source
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(prefs.t("文件预览", "File preview"))
        };
        let pad = sp::DIALOG_INSET;
        let available = ctx.content_rect().shrink(pad + sp::BLOCK_GAP).size();
        let max_height = (available.y - sp::PREVIEW_HEADER - sp::PREVIEW_CONTENT_GAP).max(sp::HIT);
        // Decode can finish between layout and paint. Both must see the
        // same result, even on the first frame of a tiny embedded image.
        let content = slot.get();
        let fitted = |texture: &TextureHandle| {
            let actual = texture.size_vec2();
            actual * (available.x / actual.x).min(max_height / actual.y).min(1.)
        };
        let width = match content {
            Some(Content::Image(texture, _)) => {
                fitted(texture).x.max(sp::DIALOG_COMPACT - 2. * pad)
            }
            None if data || raster(Path::new(&*self.source)) => sp::DIALOG_COMPACT - 2. * pad,
            _ => sp::THREAD_WIDTH,
        }
        .min(available.x);
        let id = Id::new(("local-preview", &self.source));
        let unavailable = prefs.t(
            "无法预览。仅支持当前项目内可读的文本文件和常见图片。",
            "Preview unavailable. Choose a readable text file or supported image in this project.",
        );
        let modal = dialog::overlay(ctx, id, pad).show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.;
            let header = controls::row_rect(ui, sp::PREVIEW_HEADER);
            let (label, copy, close) = header_boxes(header);
            let caption = egui::Label::new(
                egui::RichText::new(title)
                    .font(dialog::title_font(ui))
                    .line_height(Some(sp::PREVIEW_HEADER)),
            )
            .truncate();
            let mut title_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(label)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let title_response = title_ui.add(caption);
            if !data {
                title_response.on_hover_text(self.source.as_ref());
            }
            let hint = if data {
                prefs.t("复制图片", "Copy image")
            } else {
                prefs.t("复制路径", "Copy path")
            };
            if super::copy_action(
                ui,
                copy,
                id.with("copy"),
                hint,
                !data || matches!(content, Some(Content::Image(_, Some(_)))),
            ) {
                if let Some(Content::Image(_, Some(pixels))) = content {
                    ctx.copy_image((**pixels).clone());
                } else if !data {
                    ctx.copy_text(self.source.to_string());
                }
            }
            let dismiss = controls::icon_button(
                ui,
                close,
                id.with("close"),
                "x",
                prefs.t("关闭", "Close"),
                true,
            )
            .clicked();
            ui.add_space(sp::PREVIEW_CONTENT_GAP);
            match content {
                None => {
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                    });
                }
                Some(Content::Image(texture, _)) => {
                    let size = fitted(texture);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, size.y), egui::Sense::hover());
                    egui::Image::new(texture)
                        .paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
                }
                Some(Content::Text(text, truncated)) => {
                    egui::ScrollArea::vertical()
                        .id_salt(id)
                        .max_height(max_height)
                        .auto_shrink([false, true])
                        .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).monospace())
                                    .selectable(true)
                                    .wrap(),
                            );
                            if *truncated {
                                ui.label(prefs.t("仅显示前 128 KB", "Showing the first 128 KB"));
                            }
                        });
                }
                Some(Content::Unavailable) => {
                    ui.label(unavailable);
                }
            }
            dismiss
        });
        modal.inner || modal.should_close()
    }
}

pub(super) fn thumbnail(
    ui: &mut Ui,
    blocks: &mut Blocks,
    source: Arc<str>,
    native: bool,
    alt: &str,
    prefs: &Settings,
) {
    let Some(root) = blocks.root.clone() else {
        ui.label(alt);
        return;
    };
    let preview = Preview {
        root,
        source,
        native,
    };
    let slot = preview.slot(ui.ctx(), true);
    let response = match slot.get() {
        Some(Content::Image(texture, _)) => {
            let sz = texture.size_vec2();
            let scale = (ui.available_width().min(sp::PREVIEW_THUMBNAIL_WIDTH) / sz.x)
                .min(sp::PREVIEW_THUMBNAIL_HEIGHT / sz.y)
                .min(1.);
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(sz * scale)
                    .corner_radius(sp::RADIUS as u8)
                    .sense(egui::Sense::click()),
            )
        }
        None => {
            ui.add_sized(Vec2::splat(sp::ACTION_FACE), egui::Spinner::new());
            return;
        }
        Some(_) => ui.link(if alt.is_empty() {
            prefs.t("图片不可用", "Image unavailable")
        } else {
            alt
        }),
    };
    let title = prefs.t("预览图片", "Preview image");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
    {
        blocks.preview = Some(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_spacing_uses_the_visible_edges() {
        for width in [240., sp::DIALOG_COMPACT, sp::THREAD_WIDTH] {
            let header = egui::Rect::from_min_size(
                egui::pos2(sp::DIALOG_INSET, sp::DIALOG_INSET),
                egui::vec2(width - 2. * sp::DIALOG_INSET, sp::PREVIEW_HEADER),
            );
            let (label, copy, close) = header_boxes(header);
            assert!(copy.right() <= close.left());
            assert_eq!(label.left(), sp::DIALOG_INSET);
            assert_eq!(
                width - close.center().x - sp::ACTION_FACE / 2.,
                sp::DIALOG_INSET
            );
            assert_eq!(close.center().y - sp::ACTION_FACE / 2., sp::DIALOG_INSET);
            assert_eq!(
                close.center().x - copy.center().x - sp::ACTION_FACE,
                sp::PREVIEW_ACTION_GAP
            );
            assert_eq!(
                copy.center().x - sp::ACTION_FACE / 2. - label.right(),
                sp::PREVIEW_TITLE_GAP
            );
            assert!(close.left() - copy.right() < sp::PREVIEW_CONTENT_GAP);
        }
    }
    #[test]
    fn stays_inside_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("test file.rs"), "text").unwrap();
        let outside = dir.path().join("secret");
        std::fs::write(&outside, "content").unwrap();
        assert!(local_path(&root, "test%20file.rs#L3", false).is_some());
        assert!(local_path(&root, "../secret", false).is_none());
        assert!(local_path(&root, "https://example.org/x.png", false).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside, root.join("alias.png")).unwrap();
            assert!(local_path(&root, "alias.png", false).is_none());
        }
        assert!(
            decode(
                include_bytes!("../../../assets/logo/android/res/mipmap-xhdpi/ic_launcher.png"),
                48
            )
            .is_some()
        );
        assert!(decode(b"bad", 100).is_none());
    }
}
