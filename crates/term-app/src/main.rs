//! `termx` binary entrypoint.
//!
//! This is a GUI-only desktop application: launching the binary opens the native
//! GPUI main view. It takes no command-line modes or options.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use gpui::{
    AppContext, Bounds, Focusable, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, point, px, size,
};
use log::info;
use term_theme::ThemeMode;

use term_app::actions::register_keybindings;
use term_app::desktop_application;
use term_app::shell::MainView;

/// The desktop window icon, decoded once from the mainline TermX artwork.
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    use std::sync::{Arc, OnceLock};
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        image::load_from_memory(include_bytes!("../assets/app-icon.png"))
            .ok()
            .map(|img| Arc::new(img.to_rgba8()))
    })
    .clone()
}

fn main() -> Result<()> {
    let config_dir = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(".termx");
    // One-time migration: early GPUI builds persisted into `~/.termxGpu`.
    // Adopt that data only when the shared `~/.termx` directory is absent,
    // so an existing mainline install is never overwritten.
    let legacy_dir = config_dir.with_file_name(".termxGpu");
    if !config_dir.exists() && legacy_dir.exists() {
        let _ = std::fs::rename(&legacy_dir, &config_dir);
    }
    term_logging::install_panic_reporter(config_dir);
    info!("Starting TermX v{}", env!("CARGO_PKG_VERSION"));

    #[cfg(unix)]
    let instance = match term_app::single_instance::PrimaryInstance::acquire()? {
        Some(primary) => primary,
        None => return Ok(()),
    };

    desktop_application().run(move |cx| {
        register_keybindings(cx);
        term_ui::init(cx);

        let window_bounds = Bounds::new(point(px(60.0), px(40.0)), size(px(1440.0), px(900.0)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(window_bounds)),
            window_min_size: Some(size(px(800.0), px(520.0))),
            window_decorations: Some(WindowDecorations::Client),
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("termx".to_owned()),
            titlebar: Some(TitlebarOptions {
                title: Some("termx".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            icon: window_icon(),
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            ..Default::default()
        };

        let opened = cx.open_window(options, |window, cx| {
            // Publish the CSD shadow insets before the window is mapped so the
            // window manager's first placement already accounts for them
            // (mutter otherwise grows the client by 2×insets after mapping).
            window.set_client_inset(px(term_app::shell::WINDOW_SHADOW_INSET));
            let view = cx.new(|vcx| MainView::new(ThemeMode::Dark, vcx));
            view.update(cx, |main_view, vcx| {
                main_view.observe_popup_parent(window, vcx)
            });
            let weak_view = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = weak_view.update(cx, |main_view, wcx| main_view.request_exit(window, wcx));
                false
            });
            let fh = view.read(cx).focus_handle(cx);
            window.focus(&fh, cx);
            view
        });
        cx.spawn(async move |cx| {
            match opened.await {
                Ok(handle) => {
                #[cfg(unix)]
                cx.spawn(async move |cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(150))
                            .await;
                        if instance.requested() {
                            if handle
                                .update(cx, |_, window, cx| {
                                    cx.activate(true);
                                    window.activate_window();
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                })
                .detach();
                #[cfg(not(unix))]
                let _ = handle;
            }
                Err(err) => {
                    eprintln!("Failed to open GPUI desktop window: {err:#}");
                    cx.update(|app| app.quit());
                }
            }
        })
        .detach();
    });

    Ok(())
}
