use crate::{NodeId, NodeKind, RepoSnapshot};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct LayoutRect {
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub depth: u16,
}

pub fn compute_treemap(snapshot: &RepoSnapshot, root: NodeId, bounds: Rect) -> Vec<LayoutRect> {
    let mut out = Vec::new();
    layout_node(snapshot, root, bounds, 0, &mut out);
    out
}

fn layout_node(
    snapshot: &RepoSnapshot,
    node_id: NodeId,
    bounds: Rect,
    depth: u16,
    out: &mut Vec<LayoutRect>,
) {
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    if (node_id.0 as usize) >= snapshot.nodes.len() {
        return;
    }

    let children: Vec<(NodeId, u64)> = snapshot
        .treemap_children(node_id)
        .map(|child| (child.id, child.size))
        .collect();

    if children.is_empty() {
        return;
    }

    let total_size: f64 = children.iter().map(|&(_, s)| s as f64).sum();
    if total_size <= 0.0 {
        return;
    }

    // Scale byte sizes to pixel areas matching the target bounds.
    let total_area = (bounds.width as f64) * (bounds.height as f64);
    let items: Vec<(NodeId, f32)> = children
        .into_iter()
        .map(|(id, size)| (id, ((size as f64 / total_size) * total_area) as f32))
        .collect();

    let mut remaining = bounds;
    let mut row: Vec<(NodeId, f32)> = Vec::new();
    let mut placed: Vec<(NodeId, Rect)> = Vec::with_capacity(items.len());

    for item in items {
        if remaining.width <= 0.0 || remaining.height <= 0.0 {
            break;
        }
        if row.is_empty() {
            row.push(item);
            continue;
        }

        let side = remaining.width.min(remaining.height);
        let prev_worst = worst(&row, side);

        row.push(item);
        if worst(&row, side) > prev_worst {
            row.pop();
            layout_row(&row, &mut remaining, &mut placed);
            row.clear();
            row.push(item);
        }
    }

    if !row.is_empty() {
        layout_row(&row, &mut remaining, &mut placed);
    }

    for (child_id, rect) in placed {
        out.push(LayoutRect {
            node_id: child_id,
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            depth,
        });

        if snapshot.node(child_id).kind == NodeKind::Dir {
            layout_node(snapshot, child_id, rect, depth + 1, out);
        }
    }
}

fn worst(row: &[(NodeId, f32)], side: f32) -> f32 {
    if row.is_empty() || side <= 0.0 {
        return f32::INFINITY;
    }

    let mut sum = 0.0_f32;
    let mut min_area = f32::INFINITY;
    let mut max_area = 0.0_f32;

    for &(_, area) in row {
        sum += area;
        min_area = min_area.min(area);
        max_area = max_area.max(area);
    }

    if sum <= 0.0 || min_area <= 0.0 {
        return f32::INFINITY;
    }

    let s2 = side * side;
    let sum2 = sum * sum;
    ((s2 * max_area) / sum2).max(sum2 / (s2 * min_area))
}

fn layout_row(row: &[(NodeId, f32)], remaining: &mut Rect, placed: &mut Vec<(NodeId, Rect)>) {
    let sum: f32 = row.iter().map(|&(_, area)| area).sum();
    if sum <= 0.0 || remaining.width <= 0.0 || remaining.height <= 0.0 {
        return;
    }

    if remaining.width >= remaining.height {
        // Place a vertical strip on the left.
        let col_w = (sum / remaining.height).min(remaining.width);
        let mut y = remaining.y;

        for &(node_id, area) in row {
            let h = if col_w > 0.0 { area / col_w } else { 0.0 };
            placed.push((
                node_id,
                Rect {
                    x: remaining.x,
                    y,
                    width: col_w,
                    height: h,
                },
            ));
            y += h;
        }

        remaining.x += col_w;
        remaining.width = (remaining.width - col_w).max(0.0);
    } else {
        // Place a horizontal strip on top.
        let row_h = (sum / remaining.width).min(remaining.height);
        let mut x = remaining.x;

        for &(node_id, area) in row {
            let w = if row_h > 0.0 { area / row_h } else { 0.0 };
            placed.push((
                node_id,
                Rect {
                    x,
                    y: remaining.y,
                    width: w,
                    height: row_h,
                },
            ));
            x += w;
        }

        remaining.y += row_h;
        remaining.height = (remaining.height - row_h).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{Node, PathId, PathInterner};

    fn make_file(id: u32, parent: u32, path_id: PathId, size: u64) -> Node {
        Node {
            id: NodeId(id),
            path_id,
            parent: Some(NodeId(parent)),
            kind: NodeKind::File,
            size,
            children: Vec::new(),
        }
    }

    fn make_dir(
        id: u32,
        parent: Option<u32>,
        path_id: PathId,
        size: u64,
        children: Vec<u32>,
    ) -> Node {
        Node {
            id: NodeId(id),
            path_id,
            parent: parent.map(NodeId),
            kind: NodeKind::Dir,
            size,
            children: children.into_iter().map(NodeId).collect(),
        }
    }

    #[test]
    fn flat_files_area() {
        let mut interner = PathInterner::new();
        let a = interner.intern("a.rs");
        let b = interner.intern("b.rs");
        let c = interner.intern("c.rs");
        let d = interner.intern("d.rs");

        let snapshot = RepoSnapshot {
            root: NodeId::ROOT,
            nodes: vec![
                make_dir(0, None, PathId::ROOT, 24, vec![1, 2, 3, 4]),
                make_file(1, 0, a, 12),
                make_file(2, 0, b, 6),
                make_file(3, 0, c, 4),
                make_file(4, 0, d, 2),
            ],
            paths: Arc::new(interner),
            file_count: 4,
            total_size: 24,
        };

        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 6.0,
            height: 4.0,
        };
        let rects = compute_treemap(&snapshot, snapshot.root, bounds);
        assert_eq!(rects.len(), 4);

        let mut total = 0.0_f32;
        for r in &rects {
            assert!(r.width >= 0.0 && r.height >= 0.0);
            assert!(r.x >= -1e-4 && r.y >= -1e-4);
            assert!(r.x + r.width <= bounds.width + 1e-3);
            assert!(r.y + r.height <= bounds.height + 1e-3);
            total += r.width * r.height;
        }
        assert!((total - 24.0).abs() < 1e-3);
    }

    #[test]
    fn nested_dirs_area() {
        let mut interner = PathInterner::new();
        let src = interner.intern("src");
        let readme = interner.intern("README.md");
        let main_rs = interner.intern("src/main.rs");
        let lib_rs = interner.intern("src/lib.rs");

        let snapshot = RepoSnapshot {
            root: NodeId::ROOT,
            nodes: vec![
                make_dir(0, None, PathId::ROOT, 100, vec![1, 2]),
                make_dir(1, Some(0), src, 70, vec![3, 4]),
                make_file(2, 0, readme, 30),
                make_file(3, 1, main_rs, 50),
                make_file(4, 1, lib_rs, 20),
            ],
            paths: Arc::new(interner),
            file_count: 3,
            total_size: 100,
        };

        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 500.0,
        };
        let rects = compute_treemap(&snapshot, snapshot.root, bounds);
        assert_eq!(rects.len(), 4);

        let leaf_area: f32 = rects
            .iter()
            .filter(|r| snapshot.node(r.node_id).kind == NodeKind::File)
            .map(|r| r.width * r.height)
            .sum();

        assert!((leaf_area - bounds.width * bounds.height).abs() < 1.0);
    }

    #[test]
    fn empty_and_zero_size() {
        let mut interner = PathInterner::new();
        let empty = interner.intern("empty.txt");

        let snapshot = RepoSnapshot {
            root: NodeId::ROOT,
            nodes: vec![
                make_dir(0, None, PathId::ROOT, 0, vec![1]),
                make_file(1, 0, empty, 0),
            ],
            paths: Arc::new(interner),
            file_count: 1,
            total_size: 0,
        };

        let rects = compute_treemap(
            &snapshot,
            snapshot.root,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
        );
        assert!(rects.is_empty());
    }
}
