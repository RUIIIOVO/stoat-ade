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
        #[serde(default)]
        manual: bool,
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

    pub fn split(&mut self, target: u64, new: u64, branch: u64, axis: Axis) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *self = Self::Split {
                    id: branch,
                    axis,
                    ratio: 0.5,
                    manual: false,
                    a: Box::new(Self::Pane(target)),
                    b: Box::new(Self::Pane(new)),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { a, b, .. } => {
                a.split(target, new, branch, axis) || b.split(target, new, branch, axis)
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

    pub fn manual_ratio(&self) -> Option<f32> {
        match self {
            // Old workspaces used 0.5 for every untouched divider.
            Self::Split { ratio, manual, .. } if *manual || *ratio != 0.5 => Some(*ratio),
            _ => None,
        }
    }

    pub fn fraction(&self) -> f32 {
        let Self::Split { axis, a, b, .. } = self else {
            return 1.;
        };
        self.manual_ratio().unwrap_or_else(|| {
            let left = a.tracks(*axis);
            left as f32 / (left + b.tracks(*axis)) as f32
        })
    }

    pub fn set_ratio(&mut self, branch: u64, value: Option<f32>) -> bool {
        if let Self::Split {
            id,
            ratio,
            manual,
            a,
            b,
            ..
        } = self
        {
            if *id == branch {
                *manual = value.is_some();
                *ratio = value.unwrap_or(0.5).clamp(0.03, 0.97);
                return true;
            }
            return a.set_ratio(branch, value) || b.set_ratio(branch, value);
        }
        false
    }
    /// Remove a leaf and promote the adjacent subtree. A lone leaf closes its tab.
    pub fn remove(self, id: u64) -> Option<Self> {
        match self {
            Self::Pane(v) => (v != id).then_some(Self::Pane(v)),
            Self::Split {
                id: branch,
                axis,
                ratio,
                manual,
                a,
                b,
            } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Self::Split {
                    id: branch,
                    axis,
                    ratio,
                    manual,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (one, None) | (None, one) => one,
            },
        }
    }
    fn bounds(&self, p: [f32; 4], out: &mut Vec<(u64, [f32; 4])>) {
        match self {
            Self::Pane(id) => out.push((*id, p)),
            Self::Split { axis, a, b, .. } => {
                let i = usize::from(*axis == Axis::Y);
                let mut first = p;
                let mut last = p;
                first[i + 2] = p[i] + (p[i + 2] - p[i]) * self.fraction();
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
        root.set_ratio(5, Some(0.8));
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
}
