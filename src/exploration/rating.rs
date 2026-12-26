//! Ordinal outcomes use known result anchors, never a score supplied after a run.
use super::*;

pub(super) fn validate(goal: &Value, regions: &[ev::Region]) -> Result<()> {
    if goal["metric"] != "rating" {
        ensure!(goal.get("levels").is_none(), "levels require a rating goal");
        return Ok(());
    }
    let levels = goal["levels"]
        .as_array()
        .context("missing rating anchors")?;
    ensure!(
        regions.len() >= 2
            && regions[0] != regions[1]
            && queue::digest(&goal["sha256"])
            && (2..=16).contains(&levels.len()),
        "rating requires a result anchor and separate rating region"
    );
    let mut hashes = std::collections::HashSet::new();
    let mut labels = std::collections::HashSet::new();
    for level in levels {
        let label = level["label"].as_str().context("rating label required")?;
        let hash = level["sha256"].as_str().context("rating digest required")?;
        ensure!(
            level.as_object().is_some_and(|m| m.len() == 2)
                && (1..=4).contains(&label.len())
                && label.bytes().all(|b| b.is_ascii_uppercase() || b == b'+')
                && labels.insert(label)
                && queue::digest(&level["sha256"])
                && hash == hash.to_ascii_lowercase()
                && hashes.insert(hash)
                && goal["sha256"] != hash,
            "invalid or ambiguous rating anchor"
        );
    }
    number(goal, "threshold", 1, 1, levels.len() as u64)?;
    Ok(())
}

// Best first: smaller is better, just like elapsed time and action cost.
pub(super) fn rank(goal: &Value, frames: &Value) -> Option<u64> {
    if goal["metric"] != "rating" || goal["sha256"] != ev::stable(frames, 0)? {
        return None;
    }
    let observed = ev::stable(frames, 1)?;
    let mut matches = goal["levels"]
        .as_array()?
        .iter()
        .enumerate()
        .filter(|(_, v)| v["sha256"] == observed);
    let (i, _) = matches.next()?;
    matches.next().is_none().then_some(i as u64 + 1)
}

#[test]
fn ratings_require_both_pairs_and_unique_anchors() -> Result<()> {
    let mut goal = json!({"metric":"rating","sha256":"a".repeat(64),"levels":[{"label":"S","sha256":"b".repeat(64)},{"label":"A","sha256":"c".repeat(64)}]});
    let regions = [[0, 0, 8, 8], [8, 0, 8, 8]];
    validate(&goal, &regions)?;
    let frame = |n: u64| json!({"stream":"one","seq":n,"local_us":n,"samples":["a".repeat(64),"c".repeat(64)]});
    let mut frames = json!([frame(1), frame(2)]);
    assert_eq!(rank(&goal, &frames), Some(2));
    frames[1]["samples"][0] = Value::Null;
    assert_eq!(rank(&goal, &frames), None);
    frames[1] = frame(1);
    assert_eq!(rank(&goal, &frames), None);
    frames[1] = frame(2);
    goal["levels"][0]["sha256"] = json!("c".repeat(64));
    assert!(validate(&goal, &regions).is_err());
    assert_eq!(rank(&goal, &frames), None);
    Ok(())
}
