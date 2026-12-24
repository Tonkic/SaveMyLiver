//! Data-only plugin archives. Never extract paths supplied by a ZIP.
use crate::{modules::Program, packs, queue};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const MAX: usize = 9 * 1024 * 1024;
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u8,
    pub id: String,
    pub version: Version,
}
pub struct Bundle {
    pub meta: Manifest,
    pub graphs: BTreeMap<String, Value>,
}
pub fn valid(id: &str) -> Result<()> {
    ensure!(
        queue::token(id) && id == id.to_ascii_lowercase(),
        "invalid plugin id"
    );
    let device = id
        .strip_prefix("com")
        .or_else(|| id.strip_prefix("lpt"))
        .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    ensure!(
        !device && !matches!(id, "con" | "prn" | "aux" | "nul"),
        "reserved plugin id"
    );
    Ok(())
}
impl Bundle {
    fn resolve(meta: &Manifest, mut read: impl FnMut(&str) -> Result<Value>) -> Result<Program> {
        valid(&meta.id)?;
        ensure!(
            meta.format == 1
                && meta.version.to_string().len() <= 64
                && meta.version.build.is_empty(),
            "invalid plugin manifest"
        );
        Program::from_reader(&meta.id, |id| {
            valid(id)?;
            let raw = read(id)?;
            ensure!(serde_json::to_vec(&raw)?.len() < 262144, "oversized graph");
            Ok(raw)
        })
    }
    pub fn program(&self) -> Result<Program> {
        let p = Self::resolve(&self.meta, |id| {
            self.graphs
                .get(id)
                .cloned()
                .context("missing bundled dependency")
        })?;
        ensure!(
            p.graphs.len() == self.graphs.len(),
            "unreferenced dependency"
        );
        Ok(p)
    }
    pub fn info(&self) -> Result<Value> {
        let p = self.program()?;
        Ok(
            json!({"pack":p.name,"activity_name":p.graphs[&p.name].activity_name,"game_name":p.graphs[&p.name].game_name,"start_date":p.graphs[&p.name].start_date,"version":self.meta.version,"digest":p.digest,"dependencies":p.dependencies,"visual":p.graphs[&p.name].size.is_some()}),
        )
    }
    pub fn legacy(root: &Path, id: &str, version: Version) -> Result<Self> {
        let meta = Manifest {
            format: 1,
            id: id.to_owned(),
            version,
        };
        let mut graphs = BTreeMap::new();
        // Archive exactly the documents used to verify the pins, without reopening files.
        Self::resolve(&meta, |name| {
            let raw = packs::read_graph_data(root, name)?;
            graphs.insert(name.to_owned(), raw.clone());
            Ok(raw)
        })?;
        Ok(Self { meta, graphs })
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX, "plugin exceeds size limit");
        let mut z = ZipArchive::new(Cursor::new(bytes))?;
        ensure!((2..=33).contains(&z.len()), "invalid plugin file count");
        let mut files = BTreeMap::new();
        for i in 0..z.len() {
            let f = z.by_index(i)?;
            let name = f.name().to_owned();
            ensure!(
                f.is_file() && !f.is_symlink() && f.size() < 262144 && !files.contains_key(&name),
                "invalid plugin member"
            );
            let mut buf = Vec::new();
            f.take(262144).read_to_end(&mut buf)?;
            ensure!(buf.len() < 262144, "oversized member");
            files.insert(name, buf);
        }
        let meta: Manifest =
            serde_json::from_slice(&files.remove("manifest.json").context("missing manifest")?)?;
        let mut graphs = BTreeMap::from([(
            meta.id.clone(),
            serde_json::from_slice(&files.remove("graph.json").context("missing graph")?)?,
        )]);
        for (name, b) in files {
            let id = name
                .strip_prefix("modules/")
                .and_then(|s| s.strip_suffix("/graph.json"))
                .context("unexpected archive member")?;
            valid(id)?;
            ensure!(
                graphs
                    .insert(id.to_owned(), serde_json::from_slice(&b)?)
                    .is_none(),
                "duplicate graph"
            );
        }
        let b = Self { meta, graphs };
        b.program()?;
        Ok(b)
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.program()?;
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("manifest.json", options)?;
        z.write_all(&serde_json::to_vec(&self.meta)?)?;
        for (id, g) in &self.graphs {
            let name = if id == &self.meta.id {
                "graph.json".to_string()
            } else {
                format!("modules/{id}/graph.json")
            };
            z.start_file(name, options)?;
            z.write_all(&serde_json::to_vec(g)?)?;
        }
        Ok(z.finish()?.into_inner())
    }
    pub fn import(path: &Path) -> Result<Self> {
        if path.is_dir() || path.file_name().is_some_and(|n| n == "graph.json") {
            let dir = if path.is_dir() {
                path
            } else {
                path.parent().context("missing plugin directory")?
            };
            let dir = std::path::absolute(dir)?;
            return Self::legacy(
                dir.parent().context("missing parent")?,
                dir.file_name()
                    .and_then(|n| n.to_str())
                    .context("invalid name")?,
                Version::new(0, 0, 0),
            );
        }
        let m = packs::plain(path)?;
        ensure!(m.is_file() && m.len() <= MAX as u64, "invalid file");
        Self::decode(&fs::read(path)?)
    }
    pub fn export(&self, path: &Path) -> Result<()> {
        let b = self.encode()?;
        let mut file = fs::File::create_new(path)?;
        file.write_all(&b)?;
        file.sync_all()?;
        Ok(())
    }
}
