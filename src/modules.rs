//! Resolve all pinned dependencies before opening any window. Calls are control flow, not input.
use crate::{
    event::{Graph, Node},
    packs,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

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
    pub fn resolve(root: &Path, name: &str) -> Result<Self> {
        Self::from_reader(name, |id| packs::read_graph(root, id))
    }
    pub fn from_reader(
        name: &str,
        read: impl Fn(&str) -> Result<(Value, Graph, String)>,
    ) -> Result<Self> {
        let (raw, graph, digest) = read(name)?;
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
                let (_, child, actual) = read(&c.pack)?;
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
struct Scope<'a> {
    name: &'a str,
    graph: &'a Graph,
    expected: &'a [String],
    remaining: usize,
}
impl<'a> Scope<'a> {
    fn new(name: &'a str, graph: &'a Graph) -> Self {
        Self {
            name,
            graph,
            expected: &graph.entries,
            remaining: graph.budget,
        }
    }
}
pub struct Cursor<'a> {
    stack: Vec<Scope<'a>>,
    program: &'a Program,
    calls: usize,
}
impl<'a> Cursor<'a> {
    pub fn new(program: &'a Program) -> Result<Self> {
        let mut s = Self {
            stack: vec![Scope::new(&program.name, &program.graphs[&program.name])],
            program,
            calls: 0,
        };
        s.enter()?;
        Ok(s)
    }
    fn enter(&mut self) -> Result<()> {
        loop {
            let scope = self.stack.last_mut().context("empty stack")?;
            let [next] = scope.expected else {
                return Ok(());
            };
            let node = scope
                .graph
                .nodes
                .iter()
                .find(|n| n.id == *next)
                .context("invalid transition")?;
            let Some(c) = &node.call else { return Ok(()) };
            self.calls += 1;
            ensure!(
                self.calls <= 256 && self.stack.len() < 8,
                "module call limit"
            );
            self.stack.last_mut().unwrap().expected = &node.next;
            let child = self.program.graphs.get(&c.pack).context("missing module")?;
            self.stack.push(Scope::new(&c.pack, child));
        }
    }
    pub fn step_area(&self, previous: Option<&'a Node>) -> Result<[u32; 4]> {
        let scope = self.stack.last().unwrap();
        let mut active: Vec<&Node> = scope
            .graph
            .nodes
            .iter()
            .filter(|n| n.call.is_none() && scope.expected.iter().any(|id| id == &n.id))
            .collect();
        if let Some(prev) = previous
            && prev.call.is_none()
            && !active.iter().any(|n| std::ptr::eq(*n, prev))
        {
            active.push(prev);
        }
        if active.is_empty() {
            return nodes_area(scope.graph.nodes.iter().filter(|n| n.call.is_none()));
        }
        nodes_area(active)
    }
    pub fn graph(&self) -> &'a Graph {
        self.stack.last().unwrap().graph
    }
    pub fn position(&self) -> Value {
        let current = self.stack.last().unwrap();
        json!({"module":current.name,"expected":current.expected.iter().take(8).collect::<Vec<_>>(),"remaining":self.stack.iter().map(|s|s.remaining).min()})
    }
    pub fn accepts(&self, id: &str) -> bool {
        self.stack.last().unwrap().expected.iter().any(|s| s == id)
    }
    pub fn label(&self, n: &Node) -> String {
        if self.stack.len() == 1 {
            n.id.clone()
        } else {
            format!("{}::{}", self.stack.last().unwrap().name, n.id)
        }
    }
    pub fn available(&self) -> bool {
        self.stack.iter().all(|s| s.remaining > 0)
    }
    pub fn resume_entry(&mut self) -> Result<()> {
        let [root] = self.stack.as_mut_slice() else {
            anyhow::bail!("module handoff")
        };
        ensure!(root.graph.entries.len() == 1, "single entry required");
        ensure!(root.remaining >= 3, "insufficient segment budget");
        root.remaining -= 1;
        root.expected = &root.graph.entries;
        Ok(())
    }
    pub fn advance(&mut self, node: &'a Node) -> Result<()> {
        ensure!(self.available(), "action budget exhausted");
        for scope in &mut self.stack {
            scope.remaining -= 1;
        }
        self.stack.last_mut().unwrap().expected = &node.next;
        self.enter()
    }
    pub fn finish(&mut self) -> Result<bool> {
        if self.stack.len() == 1 {
            return Ok(true);
        }
        self.stack.pop();
        self.enter()?;
        Ok(false)
    }
}
