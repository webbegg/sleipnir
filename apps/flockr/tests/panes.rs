//! The pane tree, pure: split, close collapsing its parent, the neighbour by geometry, and resize
//! clamping the ratio (`scripts/check flockr_panes`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sleipnir_flockr::panes::{Axis, Closed, Dir, MAX_RATIO, MIN_RATIO, Rect, Tree};

/// 0 | 1, then 1 split down: 0 | (1 / 2).
fn three() -> Tree {
    let mut t = Tree::Leaf(0);
    assert!(t.split(0, Axis::Row, 1));
    assert!(t.split(1, Axis::Column, 2));
    t
}

#[test]
fn flockr_panes_split_puts_the_new_pane_after_the_old_one_half_and_half() {
    let mut t = Tree::Leaf(0);
    assert!(t.split(0, Axis::Row, 1));
    assert_eq!(t, Tree::Split { axis: Axis::Row, ratio: 0.5, a: Box::new(Tree::Leaf(0)), b: Box::new(Tree::Leaf(1)) });
    assert_eq!(t.leaves(), [0, 1]);
    assert!(!t.split(7, Axis::Row, 8), "no pane 7");
    assert_eq!(three().leaves(), [0, 1, 2]);
}

#[test]
fn flockr_panes_close_collapses_its_parent_into_the_sibling() {
    let mut t = three();
    assert_eq!(t.close(1), Closed::Collapsed(2), "the sibling takes its place and the focus");
    assert_eq!(t, Tree::Split { axis: Axis::Row, ratio: 0.5, a: Box::new(Tree::Leaf(0)), b: Box::new(Tree::Leaf(2)) });
    assert_eq!(t.close(0), Closed::Collapsed(2));
    assert_eq!(t, Tree::Leaf(2));
    assert_eq!(t.close(9), Closed::Missing);
    assert_eq!(t.close(2), Closed::Last, "the tab's last pane");
}

#[test]
fn flockr_panes_rects_follow_the_ratios() {
    let rects = three().rects(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
    assert_eq!(
        rects,
        [(0, Rect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }), (1, Rect { x: 0.5, y: 0.0, w: 0.5, h: 0.5 }), (2, Rect { x: 0.5, y: 0.5, w: 0.5, h: 0.5 }),]
    );
}

#[test]
fn flockr_panes_neighbour_is_the_nearest_by_geometry() {
    let t = three();
    assert_eq!(t.neighbour(0, Dir::Right), Some(1), "of 1 and 2, the one level with 0's top");
    assert_eq!(t.neighbour(2, Dir::Left), Some(0));
    assert_eq!(t.neighbour(1, Dir::Down), Some(2));
    assert_eq!(t.neighbour(2, Dir::Up), Some(1));
    assert_eq!(t.neighbour(0, Dir::Left), None, "nothing past the edge");
    assert_eq!(t.neighbour(1, Dir::Right), None);
    assert_eq!(t.neighbour(0, Dir::Up), None);
    // 0 / 1 stacked, 1 split right: from 2 (bottom right) up is 0, which spans the top.
    let mut t = Tree::Leaf(0);
    t.split(0, Axis::Column, 1);
    t.split(1, Axis::Row, 2);
    assert_eq!(t.neighbour(2, Dir::Up), Some(0));
    assert_eq!(t.neighbour(2, Dir::Left), Some(1));
}

#[test]
fn flockr_panes_resize_moves_the_nearest_divider_on_that_axis_and_clamps_it() {
    let mut t = three();
    // 2's nearest row divider is the root's: left moves it left, so the ratio falls.
    assert!(t.resize(2, Dir::Left, 0.1));
    assert!(matches!(t, Tree::Split { ratio, .. } if (ratio - 0.4).abs() < 1e-6), "{t:?}");
    // Its nearest column divider is the inner one.
    assert!(t.resize(2, Dir::Up, 0.1));
    let Tree::Split { b, .. } = &t else { panic!() };
    assert!(matches!(**b, Tree::Split { ratio, .. } if (ratio - 0.4).abs() < 1e-6), "{t:?}");
    for _ in 0..20 {
        t.resize(0, Dir::Left, 0.1);
    }
    assert!(matches!(t, Tree::Split { ratio, .. } if (ratio - MIN_RATIO).abs() < 1e-6), "{t:?}");
    for _ in 0..20 {
        t.resize(0, Dir::Right, 0.1);
    }
    assert!(matches!(t, Tree::Split { ratio, .. } if (ratio - MAX_RATIO).abs() < 1e-6), "{t:?}");
    assert!(!Tree::Leaf(0).resize(0, Dir::Right, 0.1), "no divider to move");
    assert!(!three().resize(0, Dir::Up, 0.1), "0 is in no column split");
}
