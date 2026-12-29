//! Split layout in normalized coordinates. No dependency on a windowing system.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    X,
    Y,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Layout {
    Pane(u64),
    Split {
        id: u64,
        axis: Axis,
        ratio: f32,
        a: Box<Layout>,
        b: Box<Layout>,
    },
}

impl Layout {
    pub fn leaves(&self) -> Vec<u64> {
        let mut out = Vec::new();
        self.visit(&mut |id| out.push(id));
        out
    }
    fn visit(&self, f: &mut impl FnMut(u64)) {
        match self {
            Self::Pane(id) => f(*id),
            Self::Split { a, b, .. } => {
                a.visit(f);
                b.visit(f);
            }
        }
    }
    pub fn contains(&self, id: u64) -> bool {
        match self {
            Self::Pane(v) => *v == id,
            Self::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }
    pub fn replace_pane(&mut self, target: u64, replacement: u64) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *id = replacement;
                true
            }
            Self::Pane(_) => false,
            Self::Split { a, b, .. } => {
                a.replace_pane(target, replacement) || b.replace_pane(target, replacement)
            }
        }
    }

    /// Parallel splits add tracks. Rows sharing a column require only the
    /// wider row's column count (and vice versa for vertical allocation).
    pub fn tracks(&self, dimension: Axis) -> usize {
        match self {
            Self::Pane(_) => 1,
            Self::Split { axis, a, b, .. } => {
                let first = a.tracks(dimension);
                let last = b.tracks(dimension);
                if *axis == dimension {
                    first + last
                } else {
                    first.max(last)
                }
            }
        }
    }

    pub fn split(&mut self, target: u64, new: u64, branch: u64, axis: Axis) -> bool {
        self.split_at(target, new, branch, axis, false)
    }
    pub fn split_at(
        &mut self,
        target: u64,
        new: u64,
        branch: u64,
        axis: Axis,
        before: bool,
    ) -> bool {
        let pair = if before { [new, target] } else { [target, new] };
        self.insert(target, pair, branch, axis) && self.equalize(branch)
    }
    fn insert(&mut self, target: u64, pair: [u64; 2], branch: u64, axis: Axis) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *self = Self::Split {
                    id: branch,
                    axis,
                    ratio: 0.5,
                    a: Box::new(Self::Pane(pair[0])),
                    b: Box::new(Self::Pane(pair[1])),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { a, b, .. } => {
                a.insert(target, pair, branch, axis) || b.insert(target, pair, branch, axis)
            }
        }
    }
    // Treat a contiguous row/column as a single group, even when its
    // dividers are stored at different depths in the binary tree.
    pub fn equalize(&mut self, branch: u64) -> bool {
        self.equalize_from(branch, None)
    }

    fn equalize_from(&mut self, branch: u64, parent: Option<Axis>) -> bool {
        let Self::Split { id, axis, a, b, .. } = self else {
            return false;
        };
        let axis = *axis;
        if parent != Some(axis)
            && (*id == branch
                || a.includes_divider(branch, axis)
                || b.includes_divider(branch, axis))
        {
            self.balance(axis);
            true
        } else {
            a.equalize_from(branch, Some(axis)) || b.equalize_from(branch, Some(axis))
        }
    }

    fn includes_divider(&self, branch: u64, axis: Axis) -> bool {
        match self {
            Self::Split {
                id,
                axis: here,
                a,
                b,
                ..
            } if *here == axis => {
                *id == branch
                    || a.includes_divider(branch, axis)
                    || b.includes_divider(branch, axis)
            }
            _ => false,
        }
    }

    fn balance(&mut self, axis: Axis) -> usize {
        if let Self::Split {
            axis: here,
            a,
            b,
            ratio,
            ..
        } = self
            && *here == axis
        {
            let first = a.balance(axis);
            let total = first + b.balance(axis);
            *ratio = first as f32 / total as f32;
            return total;
        }
        1
    }
    pub fn set_ratio(&mut self, branch: u64, value: f32) -> bool {
        if let Self::Split {
            id, ratio, a, b, ..
        } = self
        {
            if *id == branch {
                *ratio = value.clamp(0.03, 0.97);
                return true;
            }
            return a.set_ratio(branch, value) || b.set_ratio(branch, value);
        }
        false
    }
    /// Remove a leaf and promote the adjacent subtree. A lone leaf closes its tab.
    pub fn remove(self, id: u64) -> Option<Self> {
        self.prune(id, None).0
    }

    // Bubble a missing slot only through dividers with its own axis.
    // At the group root, redistribute the remaining slots exactly once.
    fn prune(self, id: u64, parent: Option<Axis>) -> (Option<Self>, bool) {
        match self {
            Self::Pane(v) => ((v != id).then_some(Self::Pane(v)), false),
            Self::Split {
                id: branch,
                axis,
                ratio,
                a,
                b,
            } => {
                let (a, left) = a.prune(id, Some(axis));
                let (b, right) = b.prune(id, Some(axis));
                let (mut remaining, changed) = match (a, b) {
                    (Some(a), Some(b)) => (
                        Some(Self::Split {
                            id: branch,
                            axis,
                            ratio,
                            a: Box::new(a),
                            b: Box::new(b),
                        }),
                        left || right,
                    ),
                    (one, None) | (None, one) => (one, true),
                };
                if changed && parent != Some(axis) {
                    if let Some(node) = &mut remaining {
                        node.balance(axis);
                    }
                    return (remaining, false);
                }
                (remaining, changed)
            }
        }
    }

    fn bounds(&self, p: [f32; 4], out: &mut Vec<(u64, [f32; 4])>) {
        match self {
            Self::Pane(id) => out.push((*id, p)),
            Self::Split {
                axis, ratio, a, b, ..
            } => {
                let i = usize::from(*axis == Axis::Y);
                let mut first = p;
                let mut last = p;
                first[i + 2] = p[i] + (p[i + 2] - p[i]) * ratio;
                last[i] = first[i + 2];
                a.bounds(first, out);
                b.bounds(last, out);
            }
        }
    }
    pub fn neighbor(&self, id: u64, axis: Axis, positive: bool) -> Option<u64> {
        let mut cells = vec![];
        self.bounds([0., 0., 1., 1.], &mut cells);
        let from = cells.iter().find(|(v, _)| *v == id)?.1;
        let k = usize::from(axis == Axis::Y);
        let cross = 1 - k;
        let edge = if positive { k + 2 } else { k };
        let other = if positive { k } else { k + 2 };
        cells
            .iter()
            .filter(|(v, b)| {
                *v != id
                    && (from[edge] - b[other]).abs() < 0.00001
                    && from[cross] < b[cross + 2]
                    && from[cross + 2] > b[cross]
            })
            .min_by(|(_, a), (_, b)| {
                let distance =
                    |p: &[f32; 4]| (from[cross] + from[cross + 2] - p[cross] - p[cross + 2]).abs();
                distance(a).total_cmp(&distance(b))
            })
            .map(|(v, _)| *v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_splits_track_neighbors_and_promote_siblings() {
        let mut root = Layout::Pane(1);
        assert!(root.split(1, 2, 3, Axis::X));
        assert!(root.split(2, 4, 5, Axis::Y));
        assert!(root.split(1, 6, 7, Axis::Y));
        root.set_ratio(5, 0.8);
        assert_eq!(root.neighbor(4, Axis::X, false), Some(6));
        assert_eq!(root.neighbor(4, Axis::Y, false), Some(2));
        assert_eq!(root.neighbor(4, Axis::Y, true), None);
        assert_eq!(root.neighbor(1, Axis::X, false), None);
        let root = root.remove(2).unwrap();
        assert_eq!(root.leaves(), vec![1, 6, 4]);
        assert_eq!(root.neighbor(1, Axis::X, true), Some(4));
        assert_eq!(root.neighbor(6, Axis::X, true), Some(4));
        assert!(
            root.remove(6)
                .unwrap()
                .remove(4)
                .unwrap()
                .remove(1)
                .is_none()
        );
    }

    fn spans(root: &Layout, axis: Axis) -> Vec<f32> {
        let mut cells = Vec::new();
        root.bounds([0., 0., 1., 1.], &mut cells);
        let k = usize::from(axis == Axis::Y);
        cells.iter().map(|(_, r)| r[k + 2] - r[k]).collect()
    }

    #[test]
    fn removing_any_column_or_row_balances_the_remaining_siblings() {
        for axis in [Axis::X, Axis::Y] {
            let mut root = Layout::Pane(1);
            assert!(root.split(1, 2, 10, axis));
            assert!(root.split(2, 3, 11, axis));
            for pane in [1, 2, 3] {
                let rest = root.clone().remove(pane).unwrap();
                assert_eq!(spans(&rest, axis), [0.5, 0.5]);
            }
        }
    }

    #[test]
    fn resizing_perpendicular_branches_survives_removing_a_column() {
        let mut root = Layout::Pane(1);
        root.split(1, 2, 10, Axis::X);
        root.split(2, 3, 11, Axis::X);
        root.split(1, 4, 12, Axis::Y);
        root.set_ratio(12, 0.25);
        let rest = root.remove(2).unwrap();
        assert_eq!(spans(&rest, Axis::X), [0.5, 0.5, 0.5]);
        assert_eq!(spans(&rest, Axis::Y), [0.25, 0.75, 1.]);
    }

    #[test]
    fn equalizing_an_inner_divider_does_not_touch_orthogonal_groups() {
        let mut root = Layout::Pane(1);
        root.split(1, 2, 10, Axis::X);
        root.split(2, 3, 11, Axis::Y);
        root.split(3, 4, 12, Axis::Y);
        root.set_ratio(10, 0.75);
        root.set_ratio(11, 0.75);
        root.set_ratio(12, 0.25);
        assert!(root.equalize(12));
        assert_eq!(spans(&root, Axis::X), [0.75, 0.25, 0.25, 0.25]);
        assert!(
            spans(&root, Axis::Y)[1..]
                .iter()
                .all(|v| (v - 1. / 3.).abs() < 0.0001)
        );
        // Branch 11 disappears when pane 2 closes. The root X ratio is unaffected.
        let root = root.remove(2).unwrap();
        assert_eq!(spans(&root, Axis::X), [0.75, 0.25, 0.25]);
        assert_eq!(spans(&root, Axis::Y), [1., 0.5, 0.5]);
    }

    #[test]
    fn adding_a_third_pane_balances_only_its_axis() {
        for axis in [Axis::X, Axis::Y] {
            let mut root = Layout::Pane(1);
            assert!(root.split(1, 2, 10, axis));
            root.set_ratio(10, 0.75);
            assert!(root.split(2, 3, 11, axis));
            let mut cells = Vec::new();
            root.bounds([0., 0., 1., 1.], &mut cells);
            let k = usize::from(axis == Axis::Y);
            assert!(
                cells
                    .iter()
                    .all(|(_, r)| (r[k + 2] - r[k] - 1. / 3.).abs() < 0.0001)
            );
            let mut root = root.remove(3).unwrap();
            root.set_ratio(10, 0.62);
            assert!(root.split(1, 4, 12, if axis == Axis::X { Axis::Y } else { Axis::X }));
            assert!(matches!(root,Layout::Split {ratio,..} if ratio==0.62));
        }
    }
}
