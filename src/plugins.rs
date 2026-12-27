use crate::{
    bundle::{Bundle, valid},
    packs,
};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
type State = BTreeMap<String, Vec<String>>;
fn store() -> Result<PathBuf> {
    let dir = packs::home()?.join("plugins");
    fs::create_dir_all(&dir)?;
    ensure!(packs::plain(&dir)?.is_dir(), "invalid plugin store");
    Ok(dir)
}
fn state(dir: &Path) -> Result<State> {
    let p = dir.join("active.json");
    if !p.try_exists()? {
        return Ok(State::new());
    }
    let m = packs::plain(&p)?;
    ensure!(m.is_file() && m.len() < 4194304, "invalid index");
    let s: State = serde_json::from_slice(&fs::read(p)?)?;
    for (id, h) in &s {
        valid(id)?;
        ensure!(
            !h.is_empty()
                && h.iter()
                    .all(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit())),
            "invalid history"
        );
    }
    Ok(s)
}
pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("missing directory")?)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read(dir: &Path, id: &str, h: &str) -> Result<Bundle> {
    let p = dir.join(format!("{h}.smlpack"));
    let m = packs::plain(&p)?;
    ensure!(
        m.is_file() && m.len() <= crate::bundle::MAX as u64,
        "invalid plugin file"
    );
    let bytes = fs::read(p)?;
    ensure!(hash(&bytes) == h, "installed archive changed");
    let b = Bundle::decode(&bytes)?;
    ensure!(b.meta.id == id, "plugin id mismatch");
    Ok(b)
}
fn from_state(dir: &Path, s: &State, id: &str) -> Result<Bundle> {
    valid(id)?;
    if let Some(h) = s.get(id) {
        return read(dir, id, h.last().context("empty history")?);
    }
    Bundle::legacy(&packs::directory(), id, Version::new(0, 0, 0))
}
pub fn get(id: &str) -> Result<Bundle> {
    let dir = store()?;
    from_state(&dir, &state(&dir)?, id)
}
// Local presentation only. An updated graph never inherits a previous alias.
fn label_file(dir: &Path, id: &str, digest: &str) -> PathBuf {
    dir.join(format!(
        "label-{}.json",
        hash(format!("{id}:{digest}").as_bytes())
    ))
}
pub fn organize(args: &Value) -> Result<Value> {
    let id = crate::queue::id(&args["pack"])?;
    let digest = get(id)?.program()?.digest;
    ensure!(
        args["digest"] == digest,
        "activity changed; refresh event_catalog"
    );
    let path = label_file(&store()?, id, &digest);
    let name = args["activity_name"]
        .as_str()
        .context("missing activity_name")?;
    let label = if name.is_empty() {
        None
    } else {
        crate::event::validate_name(name)?;
        Some(name)
    };
    atomic(&path, &serde_json::to_vec(&label)?)?;
    Ok(json!({"pack":id,"digest":digest,"activity_name":label,"local_only":true}))
}
pub fn list() -> Result<Value> {
    let dir = store()?;
    let s = state(&dir)?;
    let mut ids: BTreeSet<String> = s.keys().cloned().collect();
    let base = packs::directory();
    if base.try_exists()? {
        ensure!(packs::plain(&base)?.is_dir(), "invalid pack root");
        for e in fs::read_dir(&base)? {
            ids.insert(
                e?.file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid name"))?,
            );
        }
    }
    let mut items = vec![];
    for id in ids {
        let mut v = from_state(&dir, &s, &id)?.info()?;
        let path = label_file(&dir, &id, v["digest"].as_str().context("missing digest")?);
        if path.try_exists()? {
            let meta = packs::plain(&path)?;
            ensure!(
                meta.is_file() && meta.len() <= 512,
                "invalid local activity label"
            );
            let name: Option<String> = serde_json::from_slice(&fs::read(path)?)?;
            if let Some(title) = &name {
                crate::event::validate_name(title)?;
            }
            v["activity_name"] = json!(name);
            v["local_label"] = json!(true);
        }
        v["installed"] = json!(s.contains_key(&id));
        v["rollback"] = json!(s.get(&id).is_some_and(|v| v.len() > 1));
        items.push(v);
    }
    Ok(json!({"packs":items}))
}
fn transaction(change: impl FnOnce(&Path, &mut State) -> Result<Value>) -> Result<Value> {
    let dir = store()?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("install.lock"))?;
    lock.try_lock()?;
    let mut s = state(&dir)?;
    let result = change(&dir, &mut s)?;
    let bytes = serde_json::to_vec(&s)?;
    ensure!(bytes.len() < 4194304, "plugin index full");
    atomic(&dir.join("active.json"), &bytes)?;
    Ok(result)
}
pub fn install(b: Bundle, update: bool) -> Result<Value> {
    install_checked(b, update, None)
}
pub(crate) fn install_reviewed(b: Bundle, expected: &str) -> Result<Value> {
    ensure!(
        expected == "absent" || crate::queue::digest(&json!(expected)),
        "expected base digest or absent"
    );
    install_checked(b, expected != "absent", Some(expected))
}
fn install_checked(b: Bundle, update: bool, base: Option<&str>) -> Result<Value> {
    let info = b.info()?;
    let bytes = b.encode()?;
    let h = hash(&bytes);
    let id = &b.meta.id;
    transaction(|dir, s| {
        if update {
            let old = from_state(dir, s, id)?;
            if let Some(expected) = base {
                ensure!(old.program()?.digest == expected, "original changed");
            }
            ensure!(
                b.meta.version > old.meta.version,
                "update requires a newer version"
            );
            if !s.contains_key(id) {
                let prev = old.encode()?;
                let k = hash(&prev);
                atomic(&dir.join(format!("{k}.smlpack")), &prev)?;
                s.insert(id.clone(), vec![k]);
            }
        } else {
            ensure!(!s.contains_key(id), "already installed; use update");
            if base == Some("absent") {
                ensure!(
                    !packs::directory().join(id).try_exists()?,
                    "bundled pack exists; review its digest"
                );
            }
        }
        atomic(&dir.join(format!("{h}.smlpack")), &bytes)?;
        read(dir, id, &h)?;
        s.entry(id.clone()).or_default().push(h);
        Ok(info)
    })
}
fn remove(id: &str, rollback: bool) -> Result<Value> {
    valid(id)?;
    transaction(|dir, s| {
        let history = s.get_mut(id).context("not installed")?;
        if rollback {
            ensure!(history.len() > 1, "no previous version");
            history.pop();
            return from_state(dir, s, id)?.info();
        }
        s.remove(id);
        Ok(json!({"uninstalled":id,"bundled_available":packs::directory().join(id).is_dir()}))
    })
}
pub fn command(args: &[String]) -> Result<Value> {
    let a: Vec<_> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] => list(),
        ["--help"] => Ok(json!([
            "list",
            "inspect/install/import/update FILE",
            "uninstall/rollback ID",
            "export ID FILE",
            "unpack ID NEW_DIR",
            "pack DIR VERSION FILE",
            "index DIR",
            "community [INDEX]",
            "fetch INDEX ID SHA256",
            "candidate HASH",
            "promote HASH"
        ])),
        ["candidate", pin] => crate::repair::candidate(&json!(pin))?.info(),
        ["promote", pin] => {
            let (bundle, base) = crate::repair::checked_candidate(&json!(pin))?;
            install_checked(bundle, true, Some(&base))
        }
        ["inspect", p] => Bundle::import(Path::new(p))?.info(),
        [op @ ("install" | "import" | "update"), p] => {
            // Older exploration builds kept a raw ZIP here. Do not treat it
            // as a normal installation source, even through a directory alias.
            let private = packs::home()?.join("explorations");
            if private.try_exists()? {
                ensure!(
                    packs::plain(&private)?.is_dir()
                        && !Path::new(p)
                            .canonicalize()?
                            .starts_with(private.canonicalize()?),
                    "exploration storage is not an installation source"
                );
            }
            install(Bundle::import(Path::new(p))?, *op == "update")
        }
        [op @ ("uninstall" | "rollback"), id] => remove(id, *op == "rollback"),
        ["export", id, p] => {
            let b = get(id)?;
            b.export(Path::new(p))?;
            b.info()
        }
        ["pack", src, version, p] => {
            let mut b = Bundle::import(Path::new(src))?;
            b.meta.version = version.parse()?;
            b.export(Path::new(p))?;
            b.info()
        }
        ["unpack", id, dest] => {
            let b = get(id)?;
            let root = Path::new(dest);
            fs::create_dir(root)?;
            for (name, g) in &b.graphs {
                valid(name)?;
                let p = root.join(name);
                fs::create_dir(&p)?;
                fs::write(p.join("graph.json"), serde_json::to_vec(g)?)?;
            }
            b.info()
        }
        ["index", dir] => crate::community::index(Path::new(dir)),
        ["community"] => crate::community::list(crate::community::OFFICIAL_FEED),
        ["community", src] => crate::community::list(src),
        ["fetch", src, id, pin] => crate::community::fetch(src, id, pin),
        _ => bail!(
            "plugin list | inspect/install/import/update FILE | uninstall/rollback ID | export ID FILE | unpack ID NEW_DIR | pack DIR VERSION FILE | index DIR | community [INDEX] | fetch INDEX ID SHA256"
        ),
    }
}
