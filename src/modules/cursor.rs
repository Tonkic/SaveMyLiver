//! Execution state shared by offline replay and live window recognition.
use super::{Program, nodes_area};
use crate::event::{Graph, Node};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) const MAX_CALLS: usize = 256;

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
    coverage: Option<std::collections::BTreeSet<String>>,
    previous: Vec<String>,
}
impl<'a> Cursor<'a> {
    pub fn new(program: &'a Program) -> Result<Self> {
        Self::tracking(program, false)
    }
    pub fn tracking(program: &'a Program, track: bool) -> Result<Self> {
        let mut s = Self {
            stack: vec![Scope::new(&program.name, &program.graphs[&program.name])],
            program,
            calls: 0,
            coverage: track.then(std::collections::BTreeSet::new),
            previous: vec![String::new()],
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
            if let Some(seen) = &mut self.coverage {
                let last = self.previous.last_mut().unwrap();
                seen.insert(format!("{}:{last}:{}", scope.name, node.id));
                last.clone_from(&node.id);
                self.previous.push(String::new());
            }
            ensure!(
                self.calls <= MAX_CALLS && self.stack.len() < 8,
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
    pub fn visit(&mut self, node: &Node) {
        if let Some(seen) = &mut self.coverage {
            let last = self.previous.last_mut().unwrap();
            seen.insert(format!(
                "{}:{last}:{}",
                self.stack.last().unwrap().name,
                node.id
            ));
            last.clone_from(&node.id);
        }
    }
    pub fn coverage(&self) -> Value {
        json!(self.coverage)
    }
    pub fn label(&self, n: &Node) -> String {
        if self.stack.len() == 1 {
            n.id.clone()
        } else {
            format!("{}::{}", self.stack.last().unwrap().name, n.id)
        }
    }
    pub fn permits(&self, node: &Node) -> bool {
        self.available() && self.stack.iter().all(|s| s.remaining >= node.cost())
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
        ensure!(self.permits(node), "action budget exhausted");
        for scope in &mut self.stack {
            scope.remaining -= node.cost();
        }
        self.stack.last_mut().unwrap().expected = &node.next;
        self.enter()
    }
    pub fn finish(&mut self) -> Result<bool> {
        if self.stack.len() == 1 {
            return Ok(true);
        }
        self.stack.pop();
        if self.coverage.is_some() {
            self.previous.pop();
        }
        self.enter()?;
        Ok(false)
    }
}
