//! A failed local lookup is not consent to send the game name to a public search engine.
use super::ports::Knowledge;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

pub(super) fn run(source: &impl Knowledge, name: &str, args: &Value) -> Result<Value> {
    match name {
        "guide_search" => source.search(args),
        "game_guide_save" => source.save(args),
        "game_guide" => match args.get("game_name") {
            Some(game) => Ok(
                json!({"guide":source.note(game.as_str().context("missing game name")?)?,"input_authorized":false}),
            ),
            None => Ok(json!({"games":source.names()?})),
        },
        _ => bail!("unknown guide operation"),
    }
}

#[test]
fn local_miss_is_not_a_network_request() -> Result<()> {
    struct Missing;
    impl Knowledge for Missing {
        fn note(&self, _: &str) -> Result<Value> {
            Ok(Value::Null)
        }
        fn names(&self) -> Result<Vec<String>> {
            Ok(vec![])
        }
        fn save(&self, _: &Value) -> Result<Value> {
            panic!("read only")
        }
        fn search(&self, _: &Value) -> Result<Value> {
            panic!("local only")
        }
    }
    assert_eq!(
        run(&Missing, "game_guide", &json!({"game_name":"demo"}))?,
        json!({"guide":null,"input_authorized":false})
    );
    Ok(())
}
