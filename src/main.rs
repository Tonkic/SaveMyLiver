mod admin;
mod analysis;
mod anchors;
mod backend;
mod binding;
mod bridges;
mod bundle;
mod channel;
mod community;
mod connect;
#[cfg(any(windows, test))]
mod daily;
mod demonstration;
#[cfg(windows)]
mod desktop;
mod dispatch;
mod event;
mod exploration;
mod exploration_evidence;
mod frames;
#[cfg(windows)]
mod gpu;
mod guides;
#[cfg(any(windows, test))]
mod input_control;
mod journal;
mod local_paths;
mod local_state;
mod migration;
mod modules;
mod monitor;
mod multi_session;
#[cfg(any(windows, test))]
mod native_capture;
#[cfg(any(windows, test))]
mod native_host;
mod native_session;
mod ocr_onnx;
mod ocr_text;
mod packs;
mod plugins;
mod queue;
mod recognition;
mod repair;
#[cfg(any(windows, test))]
mod script_engine;
mod scripts;
mod service;
#[cfg(any(windows, test))]
mod session_agent;
mod steering;
mod system_resources;
mod targets;
#[cfg(windows)]
mod update_gate;
mod vision;
mod web;
mod window;
#[cfg(windows)]
mod window_delivery;
mod window_identity;
mod yomori;

#[cfg(test)]
mod analysis_tests;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::env;

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    #[cfg(windows)]
    let _activity = update_gate::activity(&command)?;
    match command.as_str() {
        #[cfg(windows)]
        "update-worker" => {
            ensure!(args.next().is_none(), "unexpected updater arguments");
            desktop::update::worker()?;
        }
        "compatibility" => {
            let state = match args.next().as_deref() {
                Some("on") => local_paths::access::configure(true)?,
                Some("off") => local_paths::access::configure(false)?,
                None => json!({"compatibility":local_paths::access::enabled()?}),
                _ => anyhow::bail!("compatibility [on|off]"),
            };
            println!("{state}");
        }
        "full-access" | "access-mode" => {
            let state = match args.next().as_deref() {
                Some("on") | Some("full") => local_paths::access::configure_access_mode("full")?,
                Some("off") | Some("standard") => {
                    local_paths::access::configure_access_mode("standard")?
                }
                None => json!({"access_mode":local_paths::access::access_mode()?}),
                _ => anyhow::bail!("access-mode [standard|full]"),
            };
            println!("{state}");
        }
        "install" => {
            let target = args.next();
            ensure!(args.next().is_none(), "install [TARGET|PATH.json]");
            println!(
                "{}",
                serde_json::to_string_pretty(&connect::install_target(target.as_deref())?)?
            );
        }
        "mcp-config" => {
            let format = args.next();
            ensure!(
                args.next().is_none(),
                "mcp-config [standard|pi|claude|codex|cursor|antigravity|all]"
            );
            println!(
                "{}",
                serde_json::to_string_pretty(&connect::mcp_config(format.as_deref())?)?
            );
        }
        #[cfg(windows)]
        "native-check" => {
            ensure!(args.next().is_none(), "native-check takes no arguments");
            println!("{}", native_session::check_runtime()?);
        }
        #[cfg(windows)]
        "native-session" => {
            ensure!(args.next().is_none(), "native-session takes no arguments");
            native_session::run()?;
        }
        #[cfg(windows)]
        "native-window-agent" => {
            ensure!(
                args.next().is_none(),
                "native-window-agent takes no arguments"
            );
            native_session::serve()?;
        }
        #[cfg(windows)]
        "native-automation-agent" => {
            ensure!(
                args.next().is_none(),
                "native-automation-agent takes no arguments"
            );
            native_host::offer()?;
        }
        "yomori-launch" => {
            let timeout = match args.next() {
                Some(raw) => Some(raw.parse::<u64>()?),
                None => None,
            };
            ensure!(args.next().is_none(), "yomori-launch [TIMEOUT_SECS]");
            println!(
                "{}",
                serde_json::to_string_pretty(&yomori::launch_controller(timeout)?)?
            );
        }
        "setup" => {
            let project = args.next().unwrap_or_else(|| ".".into());
            let host = args.next();
            ensure!(args.next().is_none(), "setup [PROJECT] [auto|standard|pi]");
            println!(
                "{}",
                serde_json::to_string_pretty(&connect::setup_with_host(
                    std::path::Path::new(&project),
                    host.as_deref()
                )?)?
            );
        }
        "plugin" => println!(
            "{}",
            serde_json::to_string_pretty(&service::plugin_command(&args.collect::<Vec<_>>())?)?
        ),
        "--version" => println!("SaveMyLiver {} (Rust)", env!("SML_DISPLAY_VERSION")),
        #[cfg(windows)]
        "" | "gui" | "pet" => {
            // Shortcuts use `gui`; double-clicking the executable has no args.
            // Do not elevate or acquire the main manager lock inside a child.
            let option = args.next();
            if command != "pet" && option.is_none() && native_session::in_child() {
                let _agent_activity = update_gate::activity("native-window-agent")?;
                return desktop::choose_child_access();
            }
            let retry = option.as_deref() == Some("--uac-relaunch");
            desktop::open(command == "pet", retry)?;
        }
        #[cfg(windows)]
        "pet-overlay" => {
            desktop::open_pet_overlay()?;
        }
        #[cfg(not(windows))]
        "" | "gui" | "pet" => anyhow::bail!("Desktop requires Windows; use --help"),
        "--help" | "-h" => println!(
            "savemyliver pet | gui | native-check (Windows, read only) | native-session | native-window-agent | native-automation-agent (Windows child only) | install [TARGET|PATH.json] | mcp-config [FORMAT] | setup [PROJECT] [HOST] | yomori-launch [SECS] | compatibility [on|off] | access-mode [standard|full] | full-access [on|off] | plugin list | plugin --help | mcp | doctor | demo | tools | call TOOL [JSON or - for stdin] | --version"
        ),
        "tools" => println!("{}", serde_json::to_string_pretty(&service::tools())?),
        "patrol-worker" => {
            let ch = args.next().unwrap_or_default();
            ensure!(args.next().is_none(), "unexpected worker arguments");
            scripts::patrol::worker(&ch)?;
        }
        "mcp" => {
            ensure!(args.next().is_none(), "unexpected mcp arguments");
            service::serve()?;
        }
        "demo" => println!(
            "{}",
            modules::replay(serde_json::from_str(include_str!(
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
