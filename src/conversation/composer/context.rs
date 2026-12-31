use super::*;
use crate::transcripts::Usage;

fn count(value: u64) -> String {
    let text = value.to_string();
    let mut result = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    result
}
fn usage_label(usage: Option<Usage>, zh: bool) -> String {
    let Some(Usage { used, limit }) = usage else {
        return if zh {
            "正在获取上下文用量".into()
        } else {
            "Waiting for context usage".into()
        };
    };
    let number = count(used);
    if let Some(limit) = limit.filter(|v| *v > 0) {
        let percent = used as f64 * 100. / limit as f64;
        let total = count(limit);
        if zh {
            format!("上下文已用 {percent:.1}%\n{number} / {total} tokens")
        } else {
            format!("{percent:.1}% of context used\n{number} / {total} tokens")
        }
    } else if zh {
        format!("上下文已用 {number} tokens")
    } else {
        format!("{number} context tokens used")
    }
}

pub(super) fn show(ui: &Ui, id: u64, area: Rect, usage: Option<Usage>, zh: bool, c: Palette) {
    let center = area.center();
    let r = 7.;
    let p = ui.painter();
    p.circle_stroke(center, r, (2., c.muted.gamma_multiply(0.34)));
    let label = usage_label(usage, zh);
    if let Some(Usage {
        used,
        limit: Some(limit),
    }) = usage
        && limit > 0
    {
        let fraction = (used as f32 / limit as f32).clamp(0., 1.);
        let color = if fraction >= 0.9 { c.waiting } else { c.accent };
        if used > 0 {
            let points = (0..=48)
                .map(|i| {
                    let angle = std::f32::consts::TAU * (fraction * i as f32 / 48. - 0.25);
                    center + egui::Vec2::angled(angle) * r
                })
                .collect();
            p.add(egui::Shape::line(points, (2.25, color)));
        }
    }
    let button = action(ui, area, Id::new(("context-usage", id)), &label, true);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    Popup::menu(&button)
        .align(egui::RectAlign::TOP_END)
        .show(|ui| {
            ui.label(label);
        });
}

#[test]
fn unknown_capacity_only_shows_one_count() {
    assert_eq!(
        usage_label(
            Some(Usage {
                used: 16508,
                limit: None
            }),
            true
        ),
        "上下文已用 16,508 tokens"
    );
    assert_eq!(
        usage_label(
            Some(Usage {
                used: 12345,
                limit: Some(100000)
            }),
            true
        ),
        "上下文已用 12.3%\n12,345 / 100,000 tokens"
    );
}
