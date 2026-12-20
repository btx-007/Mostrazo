#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mostrazo::{
    app::{App, WINDOW_SIZE},
    config::Config,
    loader::Loader,
};
use std::path::PathBuf;

fn main() -> eframe::Result {
    let config = Config::load();
    let loader = Loader::start();

    // Start reading the image before the window exists, so both happen at the same time.
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    let start = file.map(|f| std::path::absolute(&f).unwrap_or(f));
    #[cfg(windows)]
    let mut splash = None;
    if let Some(path) = start.as_deref().filter(|p| p.is_file()) {
        #[cfg(windows)]
        if config.fullscreen {
            splash = Some(mostrazo::splash::show(&config, loader.first_image()));
        }
        loader.want(vec![(path.into(), config.last_view)], vec![]);
    }

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Mostrazo")
        .with_fullscreen(config.fullscreen)
        .with_drag_and_drop(true)
        .with_icon(icon.unwrap_or_default());
    if !config.fullscreen {
        // Together with fullscreen, this size would win and leave a part of the screen uncovered.
        viewport = viewport.with_inner_size(WINDOW_SIZE);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "Mostrazo",
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc, config, loader, start);
            #[cfg(windows)]
            app.close_when_visible(splash);
            Ok(Box::new(app))
        }),
    )
}
