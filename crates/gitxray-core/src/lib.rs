pub mod interner;
pub mod treemap;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use gix::objs::tree::EntryKind;

pub use interner::{PathId, PathInterner};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const ROOT: Self = Self(0);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Dir,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub path_id: PathId,
    pub parent: Option<NodeId>,
    pub kind: NodeKind,
    pub size: u64,
    // Sorted by size descending.
    pub children: Vec<NodeId>,
}

#[derive(Clone, Debug)]
pub struct RepoSnapshot {
    pub root: NodeId,
    pub nodes: Vec<Node>,
    pub paths: Arc<PathInterner>,
    pub file_count: usize,
    pub total_size: u64,
}

impl RepoSnapshot {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub fn path(&self, path_id: PathId) -> &str {
        self.paths.resolve(path_id)
    }

    pub fn node_path(&self, id: NodeId) -> &str {
        self.path(self.node(id).path_id)
    }

    pub fn node_name(&self, id: NodeId) -> &str {
        let full = self.node_path(id);
        full.rsplit('/').next().unwrap_or(full)
    }

    pub fn treemap_children(&self, dir_id: NodeId) -> impl Iterator<Item = &Node> {
        self.node(dir_id)
            .children
            .iter()
            .map(|&child_id| self.node(child_id))
            .take_while(|node| node.size > 0)
    }
}

const OBJECT_CACHE_BYTES: usize = 16 * 1024 * 1024;

pub fn open_repo(path: &Path) -> anyhow::Result<RepoSnapshot> {
    let mut interner = PathInterner::new();
    let (nodes, file_count, total_size) = read_head_tree(path, &mut interner)?;

    Ok(RepoSnapshot {
        root: NodeId::ROOT,
        nodes,
        paths: Arc::new(interner),
        file_count,
        total_size,
    })
}

pub fn read_head_tree(
    path: &Path,
    interner: &mut PathInterner,
) -> anyhow::Result<(Vec<Node>, usize, u64)> {
    let mut repo = gix::open(path)
        .with_context(|| format!("failed to open git repo at {}", path.display()))?;
    repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);

    let root_tree = repo.head_tree().context("failed to read HEAD tree")?;

    let mut nodes = vec![Node {
        id: NodeId::ROOT,
        path_id: PathId::ROOT,
        parent: None,
        kind: NodeKind::Dir,
        size: 0,
        children: Vec::new(),
    }];

    let mut state = WalkState {
        repo: &repo,
        interner,
        nodes: &mut nodes,
        blob_sizes: HashMap::new(),
        path_buf: String::with_capacity(256),
        file_count: 0,
    };

    let total_size = walk_tree(&mut state, root_tree, NodeId::ROOT)?;
    let file_count = state.file_count;
    nodes[NodeId::ROOT.0 as usize].size = total_size;

    Ok((nodes, file_count, total_size))
}

struct WalkState<'a> {
    repo: &'a gix::Repository,
    interner: &'a mut PathInterner,
    nodes: &'a mut Vec<Node>,
    blob_sizes: HashMap<gix::ObjectId, u64>,
    path_buf: String,
    file_count: usize,
}

fn walk_tree(
    state: &mut WalkState<'_>,
    tree: gix::Tree<'_>,
    parent_id: NodeId,
) -> anyhow::Result<u64> {
    let mut dir_total = 0u64;
    let mut children = Vec::new();

    for entry in tree.iter() {
        let entry = entry?;

        match entry.mode().kind() {
            EntryKind::Tree => {
                let prev_len = push_segment(&mut state.path_buf, entry.filename());
                let path_id = state.interner.intern(&state.path_buf);

                let child_id = NodeId(state.nodes.len() as u32);
                state.nodes.push(Node {
                    id: child_id,
                    path_id,
                    parent: Some(parent_id),
                    kind: NodeKind::Dir,
                    size: 0,
                    children: Vec::new(),
                });
                children.push(child_id);

                let sub_tree = state.repo.find_tree(entry.object_id())?;
                let sub_size = walk_tree(state, sub_tree, child_id)?;
                state.path_buf.truncate(prev_len);

                state.nodes[child_id.0 as usize].size = sub_size;
                dir_total += sub_size;
            }
            EntryKind::Blob | EntryKind::BlobExecutable => {
                let prev_len = push_segment(&mut state.path_buf, entry.filename());
                let path_id = state.interner.intern(&state.path_buf);
                state.path_buf.truncate(prev_len);

                let oid = entry.object_id();
                let size = match state.blob_sizes.get(&oid) {
                    Some(&cached) => cached,
                    None => {
                        let size = state.repo.find_header(oid)?.size();
                        state.blob_sizes.insert(oid, size);
                        size
                    }
                };

                let child_id = NodeId(state.nodes.len() as u32);
                state.nodes.push(Node {
                    id: child_id,
                    path_id,
                    parent: Some(parent_id),
                    kind: NodeKind::File,
                    size,
                    children: Vec::new(),
                });
                children.push(child_id);

                state.file_count += 1;
                dir_total += size;
            }
            // Skip symlinks and submodules.
            EntryKind::Link | EntryKind::Commit => {}
        }
    }

    children.sort_by_key(|&id| Reverse(state.nodes[id.0 as usize].size));
    state.nodes[parent_id.0 as usize].children = children;

    Ok(dir_total)
}

fn push_segment(buf: &mut String, name: &[u8]) -> usize {
    let prev_len = buf.len();
    if !buf.is_empty() {
        buf.push('/');
    }
    match std::str::from_utf8(name) {
        Ok(s) => buf.push_str(s),
        Err(_) => buf.push_str(&String::from_utf8_lossy(name)),
    }
    prev_len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_interner_dedup() {
        let mut interner = PathInterner::new();
        assert_eq!(interner.resolve(PathId::ROOT), "");

        let a1 = interner.intern("crates/gitxray-core/src/lib.rs");
        let a2 = interner.intern("crates/gitxray-core/src/lib.rs");
        let b = interner.intern("Cargo.toml");

        assert_eq!(a1, a2);
        assert_ne!(a1, b);
        assert_eq!(interner.len(), 3);
        assert_eq!(interner.resolve(a1), "crates/gitxray-core/src/lib.rs");
    }

    #[test]
    fn snapshot_helpers() {
        let mut interner = PathInterner::new();
        let dir_path = interner.intern("src");
        let big_path = interner.intern("src/big.rs");
        let small_path = interner.intern("src/small.rs");
        let empty_path = interner.intern("src/.gitkeep");

        let nodes = vec![
            Node {
                id: NodeId(0),
                path_id: PathId::ROOT,
                parent: None,
                kind: NodeKind::Dir,
                size: 1250,
                children: vec![NodeId(1)],
            },
            Node {
                id: NodeId(1),
                path_id: dir_path,
                parent: Some(NodeId(0)),
                kind: NodeKind::Dir,
                size: 1250,
                children: vec![NodeId(2), NodeId(3), NodeId(4)],
            },
            Node {
                id: NodeId(2),
                path_id: big_path,
                parent: Some(NodeId(1)),
                kind: NodeKind::File,
                size: 1000,
                children: Vec::new(),
            },
            Node {
                id: NodeId(3),
                path_id: small_path,
                parent: Some(NodeId(1)),
                kind: NodeKind::File,
                size: 250,
                children: Vec::new(),
            },
            Node {
                id: NodeId(4),
                path_id: empty_path,
                parent: Some(NodeId(1)),
                kind: NodeKind::File,
                size: 0,
                children: Vec::new(),
            },
        ];

        let snapshot = RepoSnapshot {
            root: NodeId::ROOT,
            nodes,
            paths: Arc::new(interner),
            file_count: 3,
            total_size: 1250,
        };

        assert_eq!(snapshot.node_name(NodeId::ROOT), "");
        assert_eq!(snapshot.node_name(NodeId(1)), "src");
        assert_eq!(snapshot.node_name(NodeId(2)), "big.rs");

        let visible: Vec<NodeId> = snapshot
            .treemap_children(NodeId(1))
            .map(|n| n.id)
            .collect();
        assert_eq!(visible, vec![NodeId(2), NodeId(3)]);
    }

    #[test]
    fn open_repo_basic() {
        use std::fs;
        use std::process::Command;

        let dir = std::env::temp_dir().join(format!("gitxray_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();

        fs::write(dir.join("src/a_small.rs"), "fn a() {}").unwrap();
        fs::write(dir.join("src/z_large.rs"), "fn large() { println!(\"hello world\"); }").unwrap();
        fs::write(dir.join("src/.gitkeep"), "").unwrap();
        fs::write(dir.join("README.md"), "# Demo").unwrap();

        let git = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(status.success());
        };

        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);

        let snapshot = open_repo(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(snapshot.file_count, 4);
        assert_eq!(snapshot.total_size, 9 + 39 + 6);

        let root_children = &snapshot.node(snapshot.root).children;
        assert_eq!(root_children.len(), 2);
        assert_eq!(snapshot.node_path(root_children[0]), "src");
        assert_eq!(snapshot.node_path(root_children[1]), "README.md");

        let src_id = root_children[0];
        let src_names: Vec<&str> = snapshot
            .node(src_id)
            .children
            .iter()
            .map(|&id| snapshot.node_name(id))
            .collect();
        assert_eq!(src_names, vec!["z_large.rs", "a_small.rs", ".gitkeep"]);

        let visible: Vec<&str> = snapshot
            .treemap_children(src_id)
            .map(|n| snapshot.node_name(n.id))
            .collect();
        assert_eq!(visible, vec!["z_large.rs", "a_small.rs"]);
    }
}
