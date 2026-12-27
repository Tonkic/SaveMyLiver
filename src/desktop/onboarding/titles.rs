//! Names and aliases are for discovery only. They never authorize an installation or task.
use super::*;
use anyhow::ensure;
use serde::Deserialize;
use std::collections::BTreeSet;

pub(super) const BUNDLED: &[u8] = include_bytes!("../../../catalog/games.json");
pub(super) const LIMIT: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    format: u8,
    games: Vec<Title>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Title {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
}

pub(super) fn key(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_whitespace() && !matches!(c, ':' | '：' | '-' | '·' | '™' | '®'))
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn valid_title(s: &str) -> bool {
    valid_game(s)
        && !key(s).is_empty()
        && !s.contains(['/', '\\', '<', '>', '|', '"', '`'])
        && !s
            .chars()
            .any(|c| matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

#[derive(Default)]
pub(super) struct Titles {
    names: BTreeMap<String, String>,
    aliases: BTreeMap<String, Vec<String>>,
}

impl Titles {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= LIMIT, "game directory too large");
        let feed: Feed = serde_json::from_slice(bytes)?;
        ensure!(
            feed.format == 1 && (1..=2048).contains(&feed.games.len()),
            "invalid game directory"
        );
        let mut out = Self::default();
        for row in feed.games {
            ensure!(
                row.aliases.len() <= 24 && !out.aliases.contains_key(&row.name),
                "invalid or duplicate game"
            );
            for item in std::iter::once(&row.name).chain(&row.aliases) {
                ensure!(item.trim() == item && valid_title(item), "invalid name");
                if let Some(previous) = out.names.insert(key(item), row.name.clone()) {
                    ensure!(previous == row.name, "ambiguous alias");
                }
            }
            out.aliases.insert(row.name, row.aliases);
        }
        Ok(out)
    }
    pub(super) fn extended(bytes: &[u8]) -> Result<Self> {
        let mut result = Self::bundled();
        let remote = Self::parse(bytes)?;
        for (k, v) in remote.names {
            ensure!(
                result.names.get(&k).is_none_or(|name| name == &v),
                "conflicting built-in title"
            );
            result.names.insert(k, v);
        }
        for (name, aliases) in remote.aliases {
            let existing = result.aliases.entry(name).or_default();
            existing.extend(aliases);
            existing.sort();
            existing.dedup();
        }
        Ok(result)
    }
    pub(super) fn bundled() -> Self {
        Self::parse(BUNDLED).expect("validated built-in game names")
    }
    pub(super) fn canonical<'a>(&'a self, name: &'a str) -> &'a str {
        self.names
            .get(&key(name))
            .map_or(name.trim(), String::as_str)
    }
    pub(super) fn all(&self) -> impl Iterator<Item = &String> {
        self.aliases.keys()
    }
    pub(super) fn matches(&self, name: &str, query: &str) -> bool {
        key(name).contains(query)
            || self
                .aliases
                .get(name)
                .is_some_and(|items| items.iter().any(|a| key(a).contains(query)))
    }
    pub(super) fn selected(&self, input: &[String]) -> Vec<String> {
        let mut seen = BTreeSet::new();
        input
            .iter()
            .map(|v| self.canonical(v))
            .filter(|name| valid_title(name) && seen.insert(key(name)))
            .map(str::to_owned)
            .collect()
    }
}

pub(super) fn cached(name: &str) -> Result<Vec<u8>> {
    let dir = packs::home()?.join("local");
    ensure!(packs::plain(&dir)?.is_dir(), "invalid cache directory");
    let path = dir.join(name);
    let meta = packs::plain(&path)?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT as u64,
        "invalid cache file"
    );
    Ok(fs::read(path)?)
}

pub(super) fn cache(name: &str, bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= LIMIT, "oversized game cache");
    let dir = packs::home()?.join("local");
    fs::create_dir_all(&dir)?;
    ensure!(packs::plain(&dir)?.is_dir(), "invalid cache directory");
    plugins::atomic(&dir.join(name), bytes)
}

// Fixed endpoints only: no game name, user-supplied URL, path or client inventory.
pub(super) fn download() -> Result<Titles> {
    use std::io::Read;
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6))
        .build()?;
    for url in [
        "https://tonkic.github.io/SaveMyLiver/community/games.json",
        "https://gitee.com/savemyliver/SaveMyLiver/raw/main/catalog/games.json",
    ] {
        let Ok(response) = client.get(url).send() else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let mut bytes = Vec::new();
        if response
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && let Ok(data) = Titles::extended(&bytes)
        {
            let _ = cache("game_catalog.json", &bytes);
            return Ok(data);
        }
    }
    anyhow::bail!("game directory unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_are_exact_for_merging_and_fuzzy_only_for_search() {
        let t = Titles::bundled();
        assert_eq!(t.canonical("蓝色星原"), "蓝色星原：旅谣");
        assert!(t.matches("蓝色星原：旅谣", "promilia"));
        assert_eq!(t.canonical("明日方舟"), "明日方舟");
        assert_eq!(
            t.selected(&[
                "NTE".into(),
                "异环".into(),
                "白银之城".into(),
                "Petit Planet".into(),
                "自选".into()
            ]),
            ["异环", "白银之城", "星布谷地", "自选"]
        );
    }
    #[test]
    fn reject_ambiguous_or_executable_catalog_data() {
        for json in [
            r#"{"format":1,"games":[{"name":"A","aliases":["B"]},{"name":"b"}]}"#,
            r#"{"format":1,"games":[{"name":"A","command":"run"}]}"#,
            r#"{"format":1,"games":[]}"#,
        ] {
            assert!(Titles::parse(json.as_bytes()).is_err());
        }
        assert!(!valid_title(r"D:\private\game.exe"));
    }
}
