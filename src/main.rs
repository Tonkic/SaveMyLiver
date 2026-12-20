mod admin;
mod analysis;
mod autopilot;
mod bundle;
mod channel;
mod community;
mod connect;
mod daily;
#[cfg(windows)]
mod desktop;
mod event;
mod frames;
#[cfg(windows)]
mod gpu;
mod guides;
mod modules;
mod monitor;
mod packs;
mod plugins;
mod queue;
mod recognition;
mod repair;
mod service;
mod vision;
mod window;
mod yomori;

#[cfg(test)]
mod analysis_tests;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::env;

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    match command.as_str() {
        "compatibility" => {
            let state = match args.next().as_deref() {
                Some("on") => repair::configure(true)?,
                Some("off") => repair::configure(false)?,
                None => json!({"compatibility":repair::enabled()?}),
                _ => anyhow::bail!("compatibility [on|off]"),
            };
            println!("{state}");
        }
        "full-access" | "access-mode" => {
            let state = match args.next().as_deref() {
                Some("on") | Some("full") => repair::configure_access_mode("full")?,
                Some("off") | Some("standard") => repair::configure_access_mode("standard")?,
                None => json!({"access_mode":repair::access_mode()?}),
                _ => anyhow::bail!("access-mode [standard|full]"),
            };
            println!("{state}");
        }
        "install" => {
            ensure!(args.next().is_none(), "install takes no arguments");
            println!("{}", connect::install()?);
        }
        "setup" => {
            let project = args.next().unwrap_or_else(|| ".".into());
            ensure!(args.next().is_none(), "setup [PROJECT]");
            println!("{}", connect::setup(std::path::Path::new(&project))?);
        }
        "plugin" => println!(
            "{}",
            serde_json::to_string_pretty(&plugins::command(&args.collect::<Vec<_>>())?)?
        ),
        "--version" => println!("SaveMyLiver {} (Rust)", env!("CARGO_PKG_VERSION")),
        #[cfg(windows)]
        "" | "gui" | "pet" => desktop::open(command != "gui")?,
        #[cfg(not(windows))]
        "" | "gui" | "pet" => anyhow::bail!("Desktop requires Windows; use --help"),
        "--help" | "-h" => println!(
            "savemyliver pet | gui | install | setup [PROJECT] | compatibility [on|off] | access-mode [standard|full] | full-access [on|off] | plugin list | plugin --help | mcp | doctor | demo | tools | call TOOL [JSON or - for stdin] | --version"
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
