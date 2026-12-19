mod daily;
mod event;
mod frames;
#[cfg(windows)]
mod gpu;
mod modules;
mod packs;
mod queue;
mod service;
mod window;
mod yomori;

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::env;

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    match command.as_str() {
        "--version" => println!("SaveMyLiver {} (Rust)", env!("CARGO_PKG_VERSION")),
        "" | "--help" | "-h" => println!(
            "savemyliver mcp | doctor | demo | tools | call TOOL [JSON or - for stdin] | --version"
        ),
        "tools" => println!("{}", serde_json::to_string_pretty(&service::tools())?),
        "mcp" => {
            ensure!(args.next().is_none(), "unexpected mcp arguments");
            service::serve()?;
        }
        "demo" => println!(
            "{}",
            event::replay(serde_json::from_str(include_str!(
                "../examples/replay.json"
            ))?)?
        ),
        "doctor" | "call" => {
            let (tool, input) = if command == "doctor" {
                ("game_targets".into(), json!({}))
            } else {
                let tool = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("tool required"))?;
                let raw = args.next().unwrap_or_else(|| "{}".into());
                let input: Value = if raw == "-" {
                    serde_json::from_reader(std::io::stdin().lock())?
                } else {
                    serde_json::from_str(&raw)?
                };
                (tool, input)
            };
            ensure!(args.next().is_none(), "unexpected arguments");
            println!(
                "{}",
                serde_json::to_string_pretty(&service::dispatch(&tool, input)?)?
            );
        }
        _ => anyhow::bail!("unknown command; use --help"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
