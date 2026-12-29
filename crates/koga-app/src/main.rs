//! `koga` command line entry point.
//!
//! Usage:
//!   koga [OPTIONS]
//!
//! Options:
//!   --version              Print version and exit
//!   --help                 Print this help and exit
//!   --config <PATH>        Configuration file (default: XDG config path)
//!   --working-directory <DIR>
//!   --execute <CMD>...     Run CMD instead of the default shell
//!   --check-config         Validate the configuration and exit
//!   --print-default-config Print the default configuration and exit
//!   --diagnostics          Print platform/renderer diagnostics and exit
//!   --protocols <json|md>  Dump the protocol registry and exit
//!   --headless             Run without a GUI (PTY + core + text output)

use std::process::ExitCode;

use koga_app::headless::{self, HeadlessOptions};
use koga_config::Config;

const VERSION: &str = env!("CARGO_PKG_VERSION");

enum EarlyAction {
    CheckConfig,
    PrintDefaultConfig,
    Diagnostics,
    Protocols(String),
}

fn load_config(path: &std::path::Path, explicit: bool) -> Result<(Config, &'static str), String> {
    if explicit || path.exists() {
        Config::load(path)
            .map(|cfg| (cfg, "file"))
            .map_err(|e| format!("configuration error: {e}"))
    } else {
        Ok((Config::default(), "defaults (file missing)"))
    }
}

fn help() -> &'static str {
    "koga — just a terminal, anywhere.

USAGE:
    koga [OPTIONS]

OPTIONS:
    --version              Print version and exit
    --help                 Print this help and exit
    --config <PATH>        Configuration file
    --working-directory <DIR>
                           Start the shell in DIR
    --execute <CMD>...     Run CMD instead of the default shell
    --check-config         Validate the configuration and exit
    --print-default-config Print the default configuration and exit
    --diagnostics          Print platform diagnostics and exit
    --protocols <json|md>  Dump the protocol registry and exit
    --headless             Run without a GUI; print the final screen as text
    --cols N               Override grid columns (headless/GUI)
    --rows N               Override grid rows (headless/GUI)
    --dump-state <PATH>    With --headless: write full JSON terminal-state
                           dump after the run (differential verification)
    --diag-log <PATH>      Opt-in diagnostic recording (bounded buffer,
                           local files only, never uploaded). WARNING: may
                           capture sensitive data; review before sharing.
                           SIGUSR1 writes an on-demand snapshot.
    --diag-metadata-only   With --diag-log: record sizes/counts only,
                           never content

The GUI runner (winit + Metal/OpenGL renderers) is under development;
see docs/PLATFORM_SUPPORT.md for the current verification status."
}

fn main() -> ExitCode {
    match real_main() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("koga: {e}");
            ExitCode::from(1)
        }
    }
}

fn real_main() -> Result<u8, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path = Config::default_path();
    let mut config_explicit = false;
    let mut early_action = None;
    let mut working_dir: Option<std::path::PathBuf> = None;
    let mut command: Option<Vec<String>> = None;
    let mut headless = false;
    let mut cols_override: Option<u16> = None;
    let mut rows_override: Option<u16> = None;
    let mut dump_state: Option<std::path::PathBuf> = None;
    let mut diag_log: Option<std::path::PathBuf> = None;
    let mut diag_metadata_only = false;
    #[cfg(feature = "gui")]
    let mut smoke_duration: Option<std::time::Duration> = None;
    #[cfg(feature = "gui")]
    let mut screenshot: Option<std::path::PathBuf> = None;
    #[cfg(feature = "gui")]
    let mut smoke_script: Option<String> = None;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "--version" => {
                println!("koga {VERSION}");
                return Ok(0);
            }
            "--help" | "-h" => {
                println!("{}", help());
                return Ok(0);
            }
            "--config" => {
                i += 1;
                config_path =
                    std::path::PathBuf::from(args.get(i).ok_or("--config requires a path")?);
                config_explicit = true;
            }
            "--working-directory" => {
                i += 1;
                working_dir = Some(std::path::PathBuf::from(
                    args.get(i).ok_or("--working-directory requires a path")?,
                ));
            }
            "--execute" | "-e" => {
                i += 1;
                let rest: Vec<String> = args[i..].to_vec();
                if rest.is_empty() {
                    return Err("--execute requires a command".to_string());
                }
                command = Some(rest);
                break;
            }
            "--check-config" => early_action = Some(EarlyAction::CheckConfig),
            "--print-default-config" => early_action = Some(EarlyAction::PrintDefaultConfig),
            "--diagnostics" => early_action = Some(EarlyAction::Diagnostics),
            "--protocols" => {
                i += 1;
                let format = args
                    .get(i)
                    .ok_or("--protocols requires json or md")?
                    .clone();
                if !matches!(format.as_str(), "json" | "md" | "markdown") {
                    return Err("--protocols requires json or md".to_string());
                }
                early_action = Some(EarlyAction::Protocols(format));
            }
            "--headless" => headless = true,
            "--cols" => {
                i += 1;
                cols_override = Some(
                    args.get(i)
                        .ok_or("--cols requires a number")?
                        .parse()
                        .map_err(|_| "--cols requires a number")?,
                );
            }
            "--rows" => {
                i += 1;
                rows_override = Some(
                    args.get(i)
                        .ok_or("--rows requires a number")?
                        .parse()
                        .map_err(|_| "--rows requires a number")?,
                );
            }
            "--dump-state" => {
                i += 1;
                dump_state = Some(std::path::PathBuf::from(
                    args.get(i).ok_or("--dump-state requires a path")?,
                ));
            }
            "--diag-log" => {
                i += 1;
                diag_log = Some(std::path::PathBuf::from(
                    args.get(i).ok_or("--diag-log requires a path")?,
                ));
            }
            "--diag-metadata-only" => diag_metadata_only = true,
            #[cfg(feature = "gui")]
            "--smoke-test" => {
                i += 1;
                let secs: u64 = args
                    .get(i)
                    .ok_or("--smoke-test requires seconds")?
                    .parse()
                    .map_err(|_| "--smoke-test requires a number of seconds")?;
                smoke_duration = Some(std::time::Duration::from_secs(secs));
            }
            #[cfg(feature = "gui")]
            "--screenshot" => {
                i += 1;
                screenshot = Some(std::path::PathBuf::from(
                    args.get(i).ok_or("--screenshot requires a path")?,
                ));
            }
            #[cfg(feature = "gui")]
            "--smoke-script" => {
                i += 1;
                smoke_script = Some(
                    args.get(i)
                        .ok_or("--smoke-script requires a command")?
                        .clone(),
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    match early_action {
        Some(EarlyAction::CheckConfig) => {
            let (_, source) = load_config(&config_path, config_explicit)?;
            println!("{}: OK ({source})", config_path.display());
            return Ok(0);
        }
        Some(EarlyAction::PrintDefaultConfig) => {
            print!("{}", Config::default().to_toml_pretty());
            return Ok(0);
        }
        Some(EarlyAction::Diagnostics) => {
            print_diagnostics(&config_path, config_explicit)?;
            return Ok(0);
        }
        Some(EarlyAction::Protocols(format)) => {
            match format.as_str() {
                "json" => println!("{}", koga_protocol::registry::to_json()),
                "md" | "markdown" => println!("{}", koga_protocol::registry::to_markdown()),
                _ => unreachable!("format validated during argument parsing"),
            }
            return Ok(0);
        }
        None => {}
    }

    let (config, config_source) = load_config(&config_path, config_explicit)?;
    #[cfg(not(feature = "gui"))]
    let _ = &config_source;

    #[cfg(feature = "gui")]
    if !headless {
        let opts = koga_gui::GuiOptions {
            config: config.clone(),
            config_path: config_path.clone(),
            config_source,
            command,
            cwd: working_dir,
            cols: cols_override.unwrap_or(config.window.columns),
            rows: rows_override.unwrap_or(config.window.lines),
            smoke_test_duration: smoke_duration,
            screenshot_path: screenshot,
            smoke_script,
        };
        return koga_gui::run(opts).map(|_| 0);
    }

    if headless {
        let opts = HeadlessOptions {
            cols: cols_override.unwrap_or(config.window.columns),
            rows: rows_override.unwrap_or(config.window.lines),
            command,
            cwd: working_dir,
            dump_state_path: dump_state,
            diag_log,
            diag_metadata_only,
            ..Default::default()
        };
        let outcome = headless::run(&opts, &config)?;
        print!("{}", outcome.screen);
        return Ok(if outcome.success {
            0
        } else {
            outcome.exit_code as u8
        });
    }

    Err(
        "no display available: the GUI runner is not yet implemented in this \
         build. Use --headless to run a shell through the terminal core, or \
         see docs/PLATFORM_SUPPORT.md for renderer status."
            .to_string(),
    )
}

fn print_diagnostics(config_path: &std::path::Path, config_explicit: bool) -> Result<(), String> {
    let (cfg, config_source) = load_config(config_path, config_explicit)?;
    #[cfg(not(feature = "gui"))]
    let _ = &cfg;
    println!("koga diagnostics");
    println!("  version:           {VERSION}");
    println!("  os:                {}", std::env::consts::OS);
    println!("  arch:              {}", std::env::consts::ARCH);
    println!("  config path:       {}", config_path.display());
    println!("  config source:     {config_source}");
    println!("  config status:     valid");
    #[cfg(target_os = "macos")]
    println!(
        "  renderer:          Metal (koga-render-metal; runtime-verified only on macOS hardware)"
    );
    #[cfg(not(target_os = "macos"))]
    println!("  renderer:          OpenGL 3.3 core (koga-render-gl via glutin)");
    #[cfg(target_os = "macos")]
    println!("  display backend:   winit + AppKit/CAMetalLayer");
    #[cfg(not(target_os = "macos"))]
    println!("  display backend:   winit (X11; Wayland not yet enabled)");
    #[cfg(all(unix, not(target_os = "macos")))]
    println!("  font backend:      fontdue + fontconfig/fontdb discovery (koga-text)");
    #[cfg(any(target_os = "macos", not(unix)))]
    println!("  font backend:      fontdue + fontdb discovery (koga-text)");
    println!("  pty backend:       portable-pty (POSIX PTY / ConPTY)");
    println!("  parser:            vte 0.14 (bounded OSC buffer)");
    let (imp, part, not) = koga_protocol::registry::summary();
    println!("  protocols:         {imp} implemented, {part} partial, {not} not implemented");
    println!("  telemetry:         none (by design)");

    #[cfg(feature = "gui")]
    {
        // No window exists for this CLI probe. Label the scale explicitly;
        // the GUI reports its actual scale at startup and reload instead.
        let scale = 1.0f64;
        let px = cfg.font.size * scale as f32 * (96.0 / 72.0);
        let mut fs = koga_text::FontSystem::new(
            &cfg.font.family,
            &cfg.font.fallback,
            px,
            cfg.font.line_height,
        );
        fs.set_ligatures(cfg.font.ligatures);
        fs.set_letter_spacing(cfg.font.letter_spacing * scale as f32);
        if fs.primary_was_substituted() {
            eprintln!(
                "koga: requested font family {:?} is unavailable; using {:?} (resolved {})",
                fs.requested_family(),
                fs.primary_family(),
                fs.resolved_family().unwrap_or("unavailable")
            );
        } else if fs.resolved_family().is_none() {
            eprintln!(
                "koga: requested font family {:?} is unavailable; no font could be loaded",
                fs.requested_family()
            );
        }
        println!(
            "  font probe:        {}pt at scale 1.0 (96 DPI; not a window measurement)",
            cfg.font.size
        );
        for line in fs.diagnostics().lines() {
            println!("  {line}");
        }
    }
    Ok(())
}
