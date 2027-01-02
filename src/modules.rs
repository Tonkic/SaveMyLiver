//! Resolve all pinned dependencies before opening any window. Calls are control flow, not input.
pub(crate) mod activity;
mod cursor;
pub(crate) mod execution;
pub(crate) mod scene;
mod simulation;

use crate::event::{self, Graph, Node};
use anyhow::{Result, ensure};
pub use cursor::Cursor;
use serde_json::{Value, json};
pub use simulation::{replay, simulate};
use std::collections::BTreeMap;

// Each action consumes one frame; each module return and the root need two.
pub(crate) const MAX_REPLAY_FRAMES: usize = event::MAX_ACTIONS + 2 * (cursor::MAX_CALLS + 1);

pub struct Program {
    pub name: String,
    pub digest: String,
    pub raw: Value,
    pub graphs: BTreeMap<String, Graph>,
    pub dependencies: BTreeMap<String, String>,
}
pub fn nodes_area<'a>(nodes: impl IntoIterator<Item = &'a Node>) -> Result<[u32; 4]> {
    let mut left = u32::MAX;
    let mut top = u32::MAX;
    let mut right = 0;
    let mut bottom = 0;
    for [x, y, w, h] in nodes.into_iter().flat_map(|n| {
        n.region
            .into_iter()
            .chain(n.anchors.iter().map(|a| a.region))
            .chain(n.any_anchors.iter().map(|a| a.region))
    }) {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + w);
        bottom = bottom.max(y + h);
    }
    ensure!(left < right && top < bottom, "missing visual nodes");
    Ok([left, top, right - left, bottom - top])
}

impl Program {
    // Readers supply data, never a trusted digest or a prevalidated graph.
    pub fn from_reader(name: &str, mut read: impl FnMut(&str) -> Result<Value>) -> Result<Self> {
        let raw = read(name)?;
        let (graph, digest) = event::validate(&raw)?;
        let size = graph.size;
        let mut graphs = BTreeMap::from([(name.to_owned(), graph)]);
        let mut dependencies = BTreeMap::new();
        let mut pending = vec![name.to_owned()];
        while let Some(parent) = pending.pop() {
            let children: Vec<_> = graphs[&parent]
                .nodes
                .iter()
                .filter_map(|n| n.call.clone())
                .collect();
            for c in children {
                ensure!(c.pack != name, "recursive root call");
                if let Some(pin) = dependencies.get(&c.pack) {
                    ensure!(pin == &c.digest, "conflicting dependency pins");
                    continue;
                }
                ensure!(graphs.len() < 32, "too many dependencies");
                let (child, actual) = event::validate(&read(&c.pack)?)?;
                ensure!(
                    actual == c.digest && child.size == size,
                    "dependency digest or size changed: {}",
                    c.pack
                );
                pending.push(c.pack.clone());
                dependencies.insert(c.pack.clone(), actual);
                graphs.insert(c.pack, child);
            }
        }
        let p = Self {
            name: name.to_owned(),
            raw,
            graphs,
            digest,
            dependencies,
        };
        p.depth(name, &mut vec![], &mut BTreeMap::new())?;
        Ok(p)
    }
    fn depth(
        &self,
        name: &str,
        path: &mut Vec<String>,
        cache: &mut BTreeMap<String, usize>,
    ) -> Result<usize> {
        if let Some(v) = cache.get(name) {
            return Ok(*v);
        }
        ensure!(
            path.len() < 8 && !path.iter().any(|n| n == name),
            "recursive or deep call"
        );
        path.push(name.to_owned());
        let mut depth = 1;
        for c in self.graphs[name]
            .nodes
            .iter()
            .filter_map(|n| n.call.as_ref())
        {
            depth = depth.max(1 + self.depth(&c.pack, path, cache)?);
        }
        path.pop();
        ensure!(depth <= 8, "call depth exceeded");
        cache.insert(name.to_owned(), depth);
        Ok(depth)
    }
    pub fn info(&self) -> Value {
        json!({"pack":self.name,"digest":self.digest,"graph":self.raw,"dependencies":self.dependencies})
    }
    #[cfg(test)]
    pub fn area(&self) -> Result<[u32; 4]> {
        nodes_area(self.graphs.values().flat_map(|g| &g.nodes))
    }
}
