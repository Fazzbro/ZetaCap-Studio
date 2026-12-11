//! ZetaCap Studio native desktop GUI binary (`zetacap`).
//!
//! Handles `--mcp` CLI flag to run the headless stdio MCP server with zero stdout pollution,
//! `--screenshot <path>` for headless/automated GUI capture verification, and otherwise launches
//! the obsidian dark studio `eframe`/`egui` desktop window with no licensing gate.

mod app;
mod panels;
mod services;
mod state;
mod theme;
mod workers;

use app::ZetaCapApp;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use zetacap_core::AppConfig;

fn parse_screenshot_arg(args: &[String]) -> Option<PathBuf> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--screenshot" {
            return iter.next().map(PathBuf::from);
        }
        if let Some(val) = arg.strip_prefix("--screenshot=") {
            return Some(PathBuf::from(val));
        }
    }
    None
}

fn setup_file_logging(config: &AppConfig) {
    let _ = config.ensure_directories();
    let logs_dir = AppConfig::logs_dir();
    let _ = std::fs::create_dir_all(&logs_dir);
    let log_file = logs_dir.join("zetacap.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_file) {
        let _ = writeln!(f, "--- ZetaCap Studio (Rust) Started ---");
    }
}

fn load_window_icon(config: &AppConfig) -> Option<egui::IconData> {
    let path = config.resolve_asset_path("icon.png")?;
    let rgba = image::open(path).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--mcp") {
        if let Err(err) = services::run_mcp_server() {
            eprintln!("[zetacap --mcp] error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let app_config = AppConfig::load();
    setup_file_logging(&app_config);
    let screenshot_target = parse_screenshot_arg(&args);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ZetaCap Studio — Modern AI Captioning & VFX Suite")
        .with_inner_size([1600.0, 950.0])
        .with_min_inner_size([1024.0, 640.0]);

    if let Some(icon) = load_window_icon(&app_config) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let run_res = eframe::run_native(
        "ZetaCap Studio",
        native_options,
        Box::new(move |cc| Ok(Box::new(ZetaCapApp::new(cc, app_config, screenshot_target)))),
    );

    if let Err(err) = run_res {
        eprintln!("Failed to launch ZetaCap Studio GUI: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_screenshot_cli_flag_variants() {
        let a = vec![
            "zetacap".to_string(),
            "--screenshot".to_string(),
            "out.png".to_string(),
        ];
        assert_eq!(parse_screenshot_arg(&a), Some(PathBuf::from("out.png")));

        let b = vec![
            "zetacap".to_string(),
            "--screenshot=cap/frame.png".to_string(),
        ];
        assert_eq!(
            parse_screenshot_arg(&b),
            Some(PathBuf::from("cap/frame.png"))
        );

        let c = vec!["zetacap".to_string(), "--mcp".to_string()];
        assert_eq!(parse_screenshot_arg(&c), None);
    }
}
