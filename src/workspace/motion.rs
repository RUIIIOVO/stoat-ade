use super::{Axis, GAP, Layout};
use crate::{spacing as sp, visual::motion};
use egui::{Rect, Ui, Vec2, emath::GuiRounding, vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, Hash)]
pub(super) enum View {
    Selector,
    Projects,
    Chat,
    Terminal,
}

impl View {
    pub fn enter(self, ui: &mut Ui) -> Vec2 {
        let dx = match self {
            Self::Selector => -16.,
            Self::Projects => 16.,
            Self::Chat => -12.,
            Self::Terminal => 12.,
        };
        motion::page(ui, "pane-view", self, vec2(dx, 0.))
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaneFrame {
    pub area: Rect,
    pub visible: Rect,
    pub opacity: f32,
}

#[derive(Default)]
pub(super) struct Grid {
    // A shared pane keeps the same page identity through splits and zoom.
    pub page: u64,
    origins: HashMap<u64, Rect>,
    start: f64,
    progress: f32,
}

impl Grid {
    pub fn update(&mut self, ui: &Ui, layout: Option<&Layout>, previous: &[(u64, Rect)]) {
        let Some(layout) = layout else {
            *self = Self::default();
            return;
        };
        let leaves = layout.leaves();
        // Ratios, window resizing and focus changes don't start animations.
        if !leaves.iter().copied().eq(previous.iter().map(|p| p.0)) {
            self.origins.clear();
            if !previous.iter().any(|p| layout.contains(p.0)) {
                self.page += 1;
            } else if motion::enabled(ui) {
                self.start = ui.input(|i| i.time);
                self.origins.extend(previous.iter().copied());
                self.seed(layout);
            }
        }
        if self.moving() {
            self.progress = motion::progress(ui, self.start, 0.21);
            if self.progress >= 1. {
                self.origins.clear();
            }
        }
    }

    // Start each new branch at the edge of its old sibling, including when
    // restoring a nested split from zoom. Keep existing panes where they were
    // last painted so another split can interrupt the current one.
    fn seed(&mut self, node: &Layout) -> Option<Rect> {
        let (a, b, axis) = match node {
            Layout::Pane(id) => return self.origins.get(id).copied(),
            Layout::Split { a, b, axis, .. } => (a, b, axis),
        };
        let (old, incoming, before) = match (self.seed(a), self.seed(b)) {
            (Some(a), Some(b)) => return Some(a.union(b)),
            (None, None) => return None,
            (Some(old), None) => (old, b, false),
            (None, Some(old)) => (old, a, true),
        };
        let mut edge = old;
        let i = usize::from(*axis == Axis::Y);
        edge.min[i] = if before {
            old.min[i] - GAP
        } else {
            old.max[i] + GAP
        };
        edge.max[i] = edge.min[i];
        self.seed_edge(incoming, edge);
        Some(old)
    }

    // Adjacent rows entering from the same side share the edge without overlapping.
    fn seed_edge(&mut self, node: &Layout, edge: Rect) {
        match node {
            Layout::Pane(id) => {
                self.origins.insert(*id, edge);
            }
            Layout::Split {
                axis, ratio, a, b, ..
            } => {
                let i = usize::from(*axis == Axis::Y);
                let mut first = edge;
                let mut second = edge;
                first.max[i] = edge.min[i] + edge.size()[i] * ratio;
                second.min[i] = first.max[i];
                self.seed_edge(a, first);
                self.seed_edge(b, second);
            }
        }
    }

    pub fn moving(&self) -> bool {
        !self.origins.is_empty()
    }

    pub fn pane(&self, ui: &Ui, id: u64, target: Rect) -> PaneFrame {
        let Some(origin) = self.origins.get(&id) else {
            return PaneFrame {
                area: target,
                visible: target,
                opacity: 1.,
            };
        };
        let visible = origin
            .lerp_towards(&target, self.progress)
            .round_to_pixels(ui.ctx().pixels_per_point());
        // A reveal can start at zero width or height. Lay out controls at
        // their final size and clip them until there is room.
        let minimum = vec2(sp::PANE_MIN_WIDTH, sp::PANE_MIN_HEIGHT).min(target.size());
        let size = if origin.is_positive() {
            visible.size().max(minimum)
        } else {
            target.size()
        };
        let area = Rect::from_center_size(visible.center(), size);
        let opacity = if origin.is_positive() {
            1.
        } else {
            self.progress
        };
        PaneFrame {
            area,
            visible,
            opacity,
        }
    }
}
