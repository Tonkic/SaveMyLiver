//! Explicitly chosen local or HTTPS feeds. Catalog entries cannot redirect downloads.
use crate::{
    bundle::{self, Bundle},
    packs, plugins,
};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, io::Read, path::Path, time::Duration};

pub const OFFICIAL_FEED: &str = "https://tonkic.github.io/SaveMyLiver/community/index.json";
const MAX_INDEX_BYTES: usize = 512 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    version: Version,
    sha256: String,
    file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activity_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_date: Option<String>,
}
fn bytes(src: &str, file: Option<&str>) -> Result<Vec<u8>> {
    let max = if file.is_some() {
        bundle::MAX
    } else {
        MAX_INDEX_BYTES
    };
    let mut out = Vec::new();
    if src.starts_with("https://") {
        let mut url = reqwest::Url::parse(src)?;
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "use a public HTTPS index"
        );
        if let Some(f) = file {
            url = url.join(f)?;
        }
        let c = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        let res = c.get(url).send()?;
        ensure!(res.status().is_success(), "feed HTTP {}", res.status());
        res.take(max as u64 + 1).read_to_end(&mut out)?;
    } else {
        ensure!(!src.contains("://"), "only HTTPS and local catalogs");
        let mut p = Path::new(src).to_owned();
        if let Some(f) = file {
            p.set_file_name(f);
        }
        let m = packs::plain(&p)?;
        ensure!(m.is_file() && m.len() <= max as u64, "invalid feed file");
        out = fs::read(p)?;
    }
    ensure!(out.len() <= max, "oversized download");
    Ok(out)
}
fn validate(items: &[Entry]) -> Result<()> {
    let mut ids = BTreeSet::new();
    ensure!(items.len() <= 1024, "catalog too large");
    for e in items {
        bundle::valid(&e.id)?;
        crate::event::validate_schedule(e.game_name.as_deref(), e.start_date.as_deref())?;
        if let Some(name) = &e.activity_name {
            crate::event::validate_name(name)?;
        }
        ensure!(
            ids.insert(&e.id)
                && e.file == format!("{}.smlpack", e.id)
                && e.sha256.len() == 64
                && e.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid or duplicate catalog entry"
        );
    }
    Ok(())
}
fn entries(src: &str) -> Result<Vec<Entry>> {
    let items: Vec<Entry> = serde_json::from_slice(&bytes(src, None)?)?;
    validate(&items)?;
    Ok(items)
}
pub fn index(dir: &Path) -> Result<Value> {
    let mut rows = vec![];
    for f in fs::read_dir(dir)? {
        let path = f?.path();
        if path.extension().is_some_and(|s| s == "smlpack") {
            let b = Bundle::import(&path)?;
            rows.push(Entry {
                game_name: b.graphs[&b.meta.id]["game_name"]
                    .as_str()
                    .map(str::to_owned),
                start_date: b.graphs[&b.meta.id]["start_date"]
                    .as_str()
                    .map(str::to_owned),
                activity_name: b.graphs[&b.meta.id]["activity_name"]
                    .as_str()
                    .map(str::to_owned),
                id: b.meta.id,
                version: b.meta.version,
                sha256: plugins::hash(&fs::read(&path)?),
                file: path.file_name().unwrap().to_string_lossy().into_owned(),
            });
        }
    }
    write_index(dir, &mut rows)?;
    Ok(json!(rows))
}
fn write_index(dir: &Path, rows: &mut [Entry]) -> Result<()> {
    validate(rows)?;
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    let data = serde_json::to_vec_pretty(rows)?;
    ensure!(data.len() <= MAX_INDEX_BYTES, "catalog exceeds 512 KiB");
    plugins::atomic(&dir.join("index.json"), &data)
}
pub fn list(src: &str) -> Result<Value> {
    let mut rows = vec![];
    for e in entries(src)? {
        let local = plugins::get(&e.id).ok().map(|b| b.meta.version);
        let mut row = json!(e);
        row["available"] = json!(local.as_ref().is_none_or(|v| e.version > *v));
        row["local"] = json!(local);
        rows.push(row);
    }
    Ok(json!(rows))
}
pub fn fetch(src: &str, id: &str, pin: &str) -> Result<Value> {
    let e = entries(src)?
        .into_iter()
        .find(|e| e.id == id && e.sha256 == pin)
        .context("catalog changed; refresh before installing")?;
    let data = bytes(src, Some(&e.file))?;
    ensure!(plugins::hash(&data) == pin, "download digest mismatch");
    let b = Bundle::decode(&data)?;
    ensure!(
        e.game_name.as_deref() == b.graphs[&b.meta.id]["game_name"].as_str()
            && e.start_date.as_deref() == b.graphs[&b.meta.id]["start_date"].as_str(),
        "activity schedule mismatch"
    );
    ensure!(
        e.activity_name.as_deref() == b.graphs[&b.meta.id]["activity_name"].as_str(),
        "activity name mismatch"
    );
    ensure!(
        b.meta.id == id && b.meta.version == e.version,
        "download manifest mismatch"
    );
    plugins::install(b, plugins::get(id).is_ok())
}

#[test]
fn index_round_trips_or_preserves_the_previous_file_when_oversized() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("index.json");
    let mut rows: Vec<_> = (0..1024)
        .map(|i| {
            let id = format!("p{i:04}");
            Entry {
                file: format!("{id}.smlpack"),
                id,
                version: Version::new(1, 0, 0),
                sha256: "a".repeat(64),
                activity_name: None,
                game_name: None,
                start_date: None,
            }
        })
        .collect();
    write_index(dir.path(), &mut rows)?;
    assert_eq!(entries(path.to_str().unwrap())?.len(), 1024);
    let previous = fs::read(&path)?;
    for row in &mut rows {
        row.id.push_str(&"x".repeat(123));
        row.file = format!("{}.smlpack", row.id);
        row.activity_name = Some("活".repeat(48));
        row.game_name = Some("游".repeat(48));
    }
    validate(&rows)?;
    assert!(write_index(dir.path(), &mut rows).is_err());
    assert_eq!(fs::read(&path)?, previous);
    fs::write(&path, serde_json::to_vec_pretty(&rows)?)?;
    assert!(entries(path.to_str().unwrap()).is_err());
    Ok(())
}
