use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathId(pub u32);

impl PathId {
    pub const ROOT: Self = Self(0);
}

#[derive(Clone, Debug)]
pub struct PathInterner {
    paths: Vec<Arc<str>>,
    lookup: HashMap<Arc<str>, PathId>,
}

impl Default for PathInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl PathInterner {
    pub fn new() -> Self {
        let mut interner = Self {
            paths: Vec::new(),
            lookup: HashMap::new(),
        };
        interner.intern("");
        interner
    }

    pub fn intern(&mut self, path: &str) -> PathId {
        if let Some(&id) = self.lookup.get(path) {
            return id;
        }

        let id = PathId(self.paths.len() as u32);
        let shared: Arc<str> = Arc::from(path);
        self.paths.push(Arc::clone(&shared));
        self.lookup.insert(shared, id);
        id
    }

    pub fn get(&self, path: &str) -> Option<PathId> {
        self.lookup.get(path).copied()
    }

    pub fn resolve(&self, id: PathId) -> &str {
        &self.paths[id.0 as usize]
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}
