#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod canvas;
#[cfg(windows)]
mod desktop;
mod mcp;
mod pet;
mod run_feed;
mod state;
mod telemetry;
mod theme;
#[cfg(windows)]
mod win32_hud;

use state::{HudState, UiNotifier, DEFAULT_PORT};
use std::env;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

struct CliOptions {
    port: u16,
    config: Option<PathBuf>,
    start_hidden: bool,
    start_click_through: bool,
    open_dialog: bool,
    headless: bool,
    watch_runs: bool,
}

fn parse_cli() -> Result<CliOptions, String> {
    let mut port = env::var("SAVEMYLIVER_HUD_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let mut config: Option<PathBuf> = None;
    let mut start_hidden = false;
    let mut start_click_through = false;
    let mut open_dialog = false;
    let mut headless = false;
    let mut watch_runs = true;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "--port requires a numeric port value".to_string())?;
                port = raw
                    .parse::<u16>()
                    .map_err(|_| format!("invalid port '{raw}'"))?;
            }
            "--config" | "-c" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "--config requires a file path".to_string())?;
                config = Some(PathBuf::from(raw));
            }
            "--hidden" => {
                start_hidden = true;
            }
            "--click-through" => {
                start_click_through = true;
            }
            "--open-dialog" => {
                open_dialog = true;
            }
            "--no-run-feed" => watch_runs = false,
            "--headless" => {
                headless = true;
            }
            "--help" | "-h" => {
                eprintln!(
                    "savemyliver-hud {}\n\
                     Usage: savemyliver-hud [--port 23150] [--config path/to/companion.json] [--hidden] [--click-through] [--open-dialog] [--no-run-feed] [--headless]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }

    Ok(CliOptions {
        port,
        config,
        start_hidden,
        start_click_through,
        open_dialog,
        headless,
        watch_runs,
    })
}

fn main() {
    let opts = match parse_cli() {
        Ok(o) => o,
        Err(err) => {
            eprintln!("savemyliver-hud: {err}");
            std::process::exit(2);
        }
    };

    #[cfg(windows)]
    let _single_instance = if !opts.headless {
        match win32_hud::acquire_single_instance(opts.port) {
            Some(guard) => Some(guard),
            None => {
                // Another instance is already running on this port.
                return;
            }
        }
    } else {
        None
    };

    let mut initial_state = HudState::new(
        format!("http://127.0.0.1:{}/mcp/", opts.port),
        opts.config,
        !opts.start_hidden,
        opts.start_click_through,
    );
    if opts.open_dialog {
        initial_state.dialog_open = true;
    }
    let state = Arc::new(Mutex::new(initial_state));

    let notifier: UiNotifier = {
        #[cfg(windows)]
        {
            if opts.headless {
                Arc::new(|| {})
            } else {
                win32_hud::create_ui_notifier()
            }
        }
        #[cfg(not(windows))]
        {
            Arc::new(|| {})
        }
    };

    let server = match mcp::start_mcp_server(opts.port, Arc::clone(&state), Arc::clone(&notifier)) {
        Ok(handle) => handle,
        Err(err) => {
            eprintln!("savemyliver-hud: {err}");
            #[cfg(windows)]
            if !opts.headless {
                win32_hud::show_error_dialog(&format!(
                    "无法启动本地 MCP 服务：\n{err}\n\n可使用 --port 指定其他本地端口。"
                ));
            }
            std::process::exit(1);
        }
    };

    #[cfg(windows)]
    if !opts.headless {
        desktop::start(Arc::clone(&state), Arc::clone(&notifier));
    }

    if opts.watch_runs {
        if let Some(dir) = run_feed::directory() {
            if let Err(err) = run_feed::watch(dir, Arc::clone(&state), notifier) {
                eprintln!("savemyliver-hud: run feed unavailable: {err}");
            }
        }
    }

    #[cfg(windows)]
    if !opts.headless {
        if let Err(err) = win32_hud::run_tray_and_hud(Arc::clone(&state)) {
            eprintln!("savemyliver-hud UI error: {err}");
            server.stop();
            std::process::exit(1);
        }
        server.stop();
        return;
    }

    // Headless mode (for automated smoke checks or non-GUI environments)
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}
