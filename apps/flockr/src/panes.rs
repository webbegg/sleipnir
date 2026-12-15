//! A tab's pane tree, pure (no UI types): a pane, or a split of two subtrees along an axis at a
//! ratio. The view lays it out, and the keys split, close, move the focus by geometry and move
//! a divider.

/// A pane's id, unique in the app.
pub type PaneId = u32;

/// The narrowest a split's first side gets, as a share of the split.
pub const MIN_RATIO: f32 = 0.1;
/// The widest a split's first side gets.
pub const MAX_RATIO: f32 = 0.9;

/// How a split lays out its two sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side, the first on the left (split right).
    Row,
    /// Stacked, the first on top (split down).
    Column,
}

/// A direction on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn axis(self) -> Axis {
        match self {
            Dir::Left | Dir::Right => Axis::Row,
            Dir::Up | Dir::Down => Axis::Column,
        }
    }
}

/// A rectangle, in whatever unit the caller lays out in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What [`Tree::close`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// No such pane.
    Missing,
    /// Its parent collapsed into the sibling, whose first pane is this one: where the focus goes.
    Collapsed(PaneId),
    /// It was the tree's only pane; the tree is left as it was, for the caller to drop.
    Last,
}

/// A pane, or two subtrees split along `axis`, `a` taking `ratio` of the room.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Leaf(PaneId),
    Split { axis: Axis, ratio: f32, a: Box<Tree>, b: Box<Tree> },
}

impl Tree {
    /// The panes, in reading order (first sides first).
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<PaneId>) {
        match self {
            Tree::Leaf(id) => out.push(*id),
            Tree::Split { a, b, .. } => {
                a.collect(out);
                b.collect(out);
            }
        }
    }

    /// The first pane in reading order.
    pub fn first(&self) -> PaneId {
        match self {
            Tree::Leaf(id) => *id,
            Tree::Split { a, .. } => a.first(),
        }
    }

    pub fn contains(&self, id: PaneId) -> bool {
        match self {
            Tree::Leaf(x) => *x == id,
            Tree::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    /// Splits pane `at` along `axis`, half and half, with `new` after it. False when there is
    /// no pane `at`.
    pub fn split(&mut self, at: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Tree::Leaf(id) if *id == at => {
                *self = Tree::Split { axis, ratio: 0.5, a: Box::new(Tree::Leaf(at)), b: Box::new(Tree::Leaf(new)) };
                true
            }
            Tree::Leaf(_) => false,
            Tree::Split { a, b, .. } => a.split(at, axis, new) || b.split(at, axis, new),
        }
    }

    /// Takes pane `id` out: its parent collapses into its sibling.
    pub fn close(&mut self, id: PaneId) -> Closed {
        match self {
            Tree::Leaf(x) if *x == id => Closed::Last,
            Tree::Leaf(_) => Closed::Missing,
            Tree::Split { a, b, .. } => {
                let keep = match (a.close(id), b.close(id)) {
                    (Closed::Last, _) => std::mem::replace(&mut **b, Tree::Leaf(id)),
                    (_, Closed::Last) => std::mem::replace(&mut **a, Tree::Leaf(id)),
                    (Closed::Collapsed(f), _) | (_, Closed::Collapsed(f)) => return Closed::Collapsed(f),
                    (Closed::Missing, Closed::Missing) => return Closed::Missing,
                };
                let focus = keep.first();
                *self = keep;
                Closed::Collapsed(focus)
            }
        }
    }

    /// Each pane's rectangle in `area`.
    pub fn rects(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.lay(area, &mut out);
        out
    }

    fn lay(&self, r: Rect, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Tree::Leaf(id) => out.push((*id, r)),
            Tree::Split { axis: Axis::Row, ratio, a, b } => {
                let w = r.w * ratio;
                a.lay(Rect { w, ..r }, out);
                b.lay(Rect { x: r.x + w, w: r.w - w, ..r }, out);
            }
            Tree::Split { axis: Axis::Column, ratio, a, b } => {
                let h = r.h * ratio;
                a.lay(Rect { h, ..r }, out);
                b.lay(Rect { y: r.y + h, h: r.h - h, ..r }, out);
            }
        }
    }

    /// The pane next to `from` in `dir`: of those past its edge that overlap it across, the
    /// nearest, then the one whose middle is closest to the middle of `from`.
    pub fn neighbour(&self, from: PaneId, dir: Dir) -> Option<PaneId> {
        const EPS: f32 = 1e-4;
        let rects = self.rects(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        let (_, f) = *rects.iter().find(|(id, _)| *id == from)?;
        // (gap along `dir`, offset across it) when `c` lies past `f`'s edge and overlaps it.
        let place = |c: &Rect| -> Option<(f32, f32)> {
            let (gap, lo, hi, clo, chi) = match dir {
                Dir::Right => (c.x - (f.x + f.w), f.y, f.y + f.h, c.y, c.y + c.h),
                Dir::Left => (f.x - (c.x + c.w), f.y, f.y + f.h, c.y, c.y + c.h),
                Dir::Down => (c.y - (f.y + f.h), f.x, f.x + f.w, c.x, c.x + c.w),
                Dir::Up => (f.y - (c.y + c.h), f.x, f.x + f.w, c.x, c.x + c.w),
            };
            let overlaps = clo < hi - EPS && chi > lo + EPS;
            (gap > -EPS && overlaps).then(|| (gap, (lo.max(clo) - lo).abs()))
        };
        rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, c)| place(c).map(|p| (p, *id)))
            .min_by(|(p, _), (q, _)| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(_, id)| id)
    }

    /// Moves the divider nearest pane `at` on `dir`'s axis by `step` of its split, towards
    /// `dir`, keeping the first side between [`MIN_RATIO`] and [`MAX_RATIO`]. False when no
    /// split on that axis holds `at`.
    pub fn resize(&mut self, at: PaneId, dir: Dir, step: f32) -> bool {
        let delta = match dir {
            Dir::Right | Dir::Down => step,
            Dir::Left | Dir::Up => -step,
        };
        self.nudge(at, dir.axis(), delta)
    }

    fn nudge(&mut self, at: PaneId, on: Axis, delta: f32) -> bool {
        let Tree::Split { axis, ratio, a, b } = self else { return false };
        let inner = if a.contains(at) {
            a.nudge(at, on, delta)
        } else if b.contains(at) {
            b.nudge(at, on, delta)
        } else {
            return false;
        };
        if inner {
            return true;
        }
        if *axis != on {
            return false;
        }
        *ratio = (*ratio + delta).clamp(MIN_RATIO, MAX_RATIO);
        true
    }
}
