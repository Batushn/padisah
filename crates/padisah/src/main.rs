//! Padisah — open-source sampler, MIDI controller and macro pad software
//! for Native Instruments Maschine controllers.
//!
//! Not affiliated with Native Instruments. "Maschine" is a trademark of
//! Native Instruments GmbH.

mod audio;
mod brand;
mod config;
mod edit;
mod engine;
mod factory;
mod fx;
mod gui;
mod keys;
mod kit;
mod library;
mod midi;
mod mixer;
mod song;
mod store;
mod stretch;
mod synth;
mod theme;

use engine::{Shared, Status};
use parking_lot::Mutex;
use std::sync::Arc;

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,zbus=warn,tracing=warn,wgpu=warn,wgpu_hal=warn,wgpu_core=warn,naga=warn,egui_wgpu=warn,winit=warn,calloop=warn")).init();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "padisah [--headless] [--install-kit <folder|zip>] [--list-audio]\n\n  --headless      run without a window (controller only)\n  --install-kit   install a kit folder or zip into the library\n  --list-audio    list audio devices"
        );
        return Ok(());
    }
    if args.iter().any(|a| a == "--list-audio") {
        println!("Outputs:");
        audio::output_device_names()
            .iter()
            .for_each(|d| println!("  {d}"));
        println!("Inputs:");
        audio::input_device_names()
            .iter()
            .for_each(|d| println!("  {d}"));
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--install-kit") {
        let src = std::path::PathBuf::from(
            args.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("usage: --install-kit <folder or zip>"))?,
        );
        let library = config::Settings::load().primary_library();
        let group = if src.is_dir() {
            kit::install_from_dir(&src, &library)?
        } else {
            kit::install_from_zip(&std::fs::read(&src)?, &library, "")?
        };
        println!(
            "Installed \"{}\" ({} pads)",
            group.name,
            group.pads.iter().filter(|p| p.sample.is_some()).count()
        );
        return Ok(());
    }
    let headless = args.iter().any(|a| a == "--headless");

    let settings = config::Settings::load();
    let mut session = config::Session::load();
    let theme = theme::find_theme(&settings.theme);
    std::fs::create_dir_all(settings.primary_library().join("Recordings")).ok();
    std::fs::create_dir_all(settings.primary_library().join("Kits")).ok();
    factory::install_if_needed(&settings.primary_library(), &mut session);

    let shared = Arc::new(Mutex::new(Shared {
        settings,
        session,
        theme,
        library: Arc::new(Vec::new()),
        status: Status::default(),
    }));
    let (tx, engine) = engine::spawn(shared.clone());

    // Ctrl+C / SIGTERM: let the engine save and turn the lights off first
    let quit_tx = tx.clone();
    ctrlc_handler(move || {
        let _ = quit_tx.send(engine::Command::Quit);
        if !headless {
            std::thread::sleep(std::time::Duration::from_millis(400));
            std::process::exit(0);
        }
    });
    if headless {
        let _ = engine.join();
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Padisah")
            .with_app_id("padisah")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([900.0, 600.0])
            .with_drag_and_drop(true)
            .with_icon(brand::icon(128)),
        ..Default::default()
    };
    let app_tx = tx.clone();
    let result = eframe::run_native(
        "Padisah",
        options,
        Box::new(move |cc| Ok(Box::new(gui::PadisahApp::new(&cc.egui_ctx, shared, app_tx)))),
    );
    let _ = tx.send(engine::Command::Quit);
    let _ = engine.join();
    result.map_err(|e| anyhow::anyhow!("{e}"))
}

/// Minimal Ctrl+C / SIGTERM handling for headless mode without extra crates.
fn ctrlc_handler(f: impl Fn() + Send + 'static) {
    #[cfg(unix)]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        static STOP: AtomicBool = AtomicBool::new(false);
        extern "C" fn on_signal(_: i32) {
            STOP.store(true, Ordering::SeqCst);
        }
        unsafe extern "C" {
            fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        }
        unsafe {
            signal(2, on_signal); // SIGINT
            signal(15, on_signal); // SIGTERM
        }
        std::thread::spawn(move || {
            while !STOP.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            f();
        });
    }
    #[cfg(not(unix))]
    {
        let _ = f; // on Windows the process is simply terminated
    }
}
