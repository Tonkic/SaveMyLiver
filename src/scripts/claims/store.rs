//! Only the reviewed local recipe selects the target. Pending records contain no paths.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs,
    io::Read,
    path::{Component, PathBuf},
};

const RECIPES: &str = "local/reward_recovery.json";
const LIMIT: u64 = 262144;

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let m = packs::plain(path)?;
    ensure!(
        m.is_file() && m.len() <= limit,
        "invalid local recovery file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == m.len(), "file changed during read");
    Ok(bytes)
}

pub(super) fn recipes(root: &Path) -> Result<Value> {
    let path = root.join(RECIPES);
    if !path.try_exists()? {
        return Ok(json!({}));
    }
    let v: Value = serde_json::from_slice(&read(&path, LIMIT)?)
        .map_err(|_| anyhow::anyhow!("invalid local recipes"))?;
    ensure!(
        v["format"] == 1 && v["recipes"].is_object(),
        "invalid local recovery format"
    );
    Ok(v["recipes"].clone())
}

fn target(recipe: &Value) -> Result<PathBuf> {
    let p = PathBuf::from(
        recipe["config_path"]
            .as_str()
            .context("missing config path")?,
    );
    ensure!(
        p.is_absolute()
            && !p.to_string_lossy().starts_with(r"\\")
            && !p.to_string_lossy().starts_with("//")
            && p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json")),
        "expected a local JSON file"
    );
    for c in p.components() {
        match c {
            Component::ParentDir | Component::CurDir => bail!("untrusted path"),
            Component::Normal(name) => ensure!(
                !name.to_string_lossy().contains(':'),
                "invalid path component"
            ),
            _ => (),
        }
    }
    for dir in p.ancestors().skip(1) {
        ensure!(packs::plain(dir)?.is_dir(), "unsafe config directory");
    }
    Ok(p)
}

// A recipe can only remove selections. Every array must be covered; one existing
// reviewed selection survives. Refuse nested selectors and ambiguous JSON keys.
fn object(data: &[u8]) -> Result<serde_json::Map<String, Value>> {
    use serde::de::{Deserializer, MapAccess, Visitor};
    struct Flat;
    impl<'de> Visitor<'de> for Flat {
        type Value = serde_json::Map<String, Value>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("flat task settings")
        }
        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut out = serde_json::Map::new();
            while let Some((k, v)) = map.next_entry::<String, Value>()? {
                if v.is_object()
                    || v.as_array()
                        .is_some_and(|a| a.iter().any(|x| !x.is_string()))
                    || out.insert(k, v).is_some()
                {
                    return Err(serde::de::Error::custom("invalid or duplicate selector"));
                }
            }
            Ok(out)
        }
    }
    let mut parser = serde_json::Deserializer::from_slice(data);
    let result = Deserializer::deserialize_map(&mut parser, Flat)?;
    parser.end()?;
    Ok(result)
}

pub(super) fn reduce(original: &[u8], recipe: &Value) -> Result<Value> {
    let expected = recipe["config_sha256"]
        .as_str()
        .context("missing reviewed config hash")?;
    ensure!(
        plugins::hash(original).eq_ignore_ascii_case(expected),
        "configuration changed; review again"
    );
    let mut settings = object(original)?;
    let fields = recipe["fields"].as_object().context("missing selectors")?;
    ensure!(
        settings.values().filter(|x| x.is_array()).count() == fields.len(),
        "review every task array"
    );
    let mut count = 0;
    let mut changed = false;
    for (key, selection) in fields {
        let items = selection.as_array().context("invalid selection")?;
        let current = settings.get_mut(key).context("unknown selector")?;
        let prior = current.as_array().context("cannot patch scalar settings")?;
        ensure!(
            items
                .iter()
                .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()) && prior.contains(v)),
            "cannot add tasks"
        );
        changed |= prior != items;
        count += items.len();
        *current = selection.clone();
    }
    ensure!(
        count == 1 && changed,
        "expected a strict reduction to one reviewed reward"
    );
    Ok(Value::Object(settings))
}

pub(super) fn pin(args: &Value, recipe: &Value) -> Value {
    json!({"channel":args["channel_id"],"task":args["task"],"batch":args["batch_id"],"run":args["run_id"],"digest":args["task_digest"],"recipe":plugins::hash(recipe.to_string().as_bytes())})
}

pub(super) fn load(root: &Path) -> Result<Value> {
    let record: Value = serde_json::from_slice(&read(&root.join(PENDING), 2 * LIMIT)?)?;
    ensure!(
        record["format"] == 2,
        "legacy recovery needs local inspection"
    );
    Ok(record)
}
pub(super) fn reserve(root: &Path, recipe: &Value, id: &Value) -> Result<Value> {
    let file = target(recipe)?;
    let original = read(&file, LIMIT)?;
    let reduced = reduce(&original, recipe)?;
    let record =
        json!({"format":2,"source":id,"phase":"prepared","original":STANDARD.encode(&original)});
    dispatch::record_pending(&root.join(PENDING), record)?;
    let saved = load(root)?;
    ensure!(
        saved["source"] == *id
            && saved["original"] == STANDARD.encode(&original)
            && read(&file, LIMIT)? == original,
        "recovery state changed"
    );
    let bytes = serde_json::to_vec(&reduced)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "temporary config exceeds limit"
    );
    plugins::atomic(&file, &bytes)
        .map_err(|_| anyhow::anyhow!("temporary config write failed; inspect pending recovery"))?;
    verify_config(recipe, &saved)?;
    Ok(saved)
}

fn original(state: &Value) -> Result<Vec<u8>> {
    Ok(STANDARD.decode(state["original"].as_str().context("missing backup")?)?)
}

pub(super) fn verify_config(recipe: &Value, state: &Value) -> Result<()> {
    let actual = read(&target(recipe)?, LIMIT)?;
    ensure!(
        Value::Object(object(&actual)?) == reduce(&original(state)?, recipe)?,
        "temporary configuration changed"
    );
    Ok(())
}

pub(super) fn advance(
    root: &Path,
    state: &mut Value,
    phase: &str,
    batch: Option<&str>,
) -> Result<()> {
    ensure!(load(root)? == *state, "recovery record changed");
    state["phase"] = json!(phase);
    state["claim_batch"] = json!(batch);
    plugins::atomic(&root.join(PENDING), &serde_json::to_vec(state)?)
}

pub(super) fn restore(root: &Path, recipe: &Value, state: &Value) -> Result<()> {
    let file = target(recipe)?;
    let backup = original(state)?;
    let expected = reduce(&backup, recipe)?;
    let current = read(&file, LIMIT)?;
    ensure!(load(root)? == *state, "pending record changed");
    if current != backup {
        ensure!(
            Value::Object(object(&current)?) == expected && read(&file, LIMIT)? == current,
            "external changes detected; keep backup for review"
        );
        plugins::atomic(&file, &backup)
            .map_err(|_| anyhow::anyhow!("restore failed; backup retained"))?;
    }
    ensure!(
        read(&file, LIMIT)? == backup && load(root)? == *state,
        "restore not verified"
    );
    fs::remove_file(root.join(PENDING))?;
    Ok(())
}
