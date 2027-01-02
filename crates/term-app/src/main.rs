//! `termx` binary entrypoint.
//!
//! This is a GUI-only desktop application: launching the binary opens the native
//! GPUI main view. It takes no command-line modes or options.

use std::time::Duration;

use anyhow::Result;
use gpui::{
    AppContext, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, point, px, size,
};
use log::info;
use term_persist::{LayoutState, Store, default_config_dir};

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

/// On X11, GPUI talks to input methods through XIM. Some desktop sessions leave
/// `XMODIFIERS` empty or point it at ibus even when fcitx5 is the active input
/// method, in which case fcitx5 never sees key events. Normalize it before the
/// X11/XIM connection is opened.
#[cfg(target_os = "linux")]
fn ensure_fcitx_xim_modifiers() {
    use std::path::PathBuf;

    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var_os("DISPLAY").is_none()
    {
        return;
    }
    let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) else {
        return;
    };
    if !PathBuf::from(runtime_dir).join("fcitx5").exists() {
        return;
    }
    let modifiers = std::env::var("XMODIFIERS").unwrap_or_default();
    if modifiers.split('@').any(|part| part.starts_with("im=fcitx")) {
        return;
    }
    log::info!("Detected running fcitx5 on X11; setting XMODIFIERS=@im=fcitx for XIM");
    // SAFETY: called once on the main thread before any GUI or X11 threads start.
    unsafe { std::env::set_var("XMODIFIERS", "@im=fcitx") };
}

fn main() -> Result<()> {
    #[cfg(target_os = "linux")]
    ensure_fcitx_xim_modifiers();

    let config_dir = default_config_dir();
    // One-time migration: early GPUI builds persisted into `~/.termxGpu`.
    // Adopt that data only when the shared `~/.termx` directory is absent,
    // so an existing mainline install is never overwritten.
    let legacy_dir = config_dir.with_file_name(".termxGpu");
    if !config_dir.exists() && legacy_dir.exists() {
        let _ = std::fs::rename(&legacy_dir, &config_dir);
    }
    term_log::install_panic_reporter(config_dir.clone());
    term_log::install_logger(config_dir.clone());
    info!("Starting TermX v{}", env!("CARGO_PKG_VERSION"));

    let store = Store::new(config_dir);
    term_app::shell::MainView::generate_builtin_terminal_themes();
    let (workspace, persistence) = match store.load_workspace() {
        Ok(workspace) => (workspace, Some(store)),
        Err(error) => {
            log::warn!("Could not load workspace; persistence is disabled: {error}");
            (LayoutState::default(), None)
        }
    };
    let initial_theme = workspace.theme_mode;
    let (initial_window_width, initial_window_height) = workspace.window_size();

    #[cfg(unix)]
    let instance = match term_app::single_instance::PrimaryInstance::acquire()? {
        Some(primary) => primary,
        None => return Ok(()),
    };

    desktop_application().run(move |cx| {
        register_keybindings(cx);
        term_ui::init(cx);
        term_ui::theme::Theme::set(initial_theme, cx);

        let window_bounds = Bounds::new(
            point(px(60.0), px(40.0)),
            size(px(initial_window_width), px(initial_window_height)),
        );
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

        let opened = cx.open_window(options, move |window, cx| {
            // Publish the CSD shadow insets before the window is mapped so the
            // window manager's first placement already accounts for them
            // (mutter otherwise grows the client by 2×insets after mapping).
            window.set_client_inset(px(term_app::shell::WINDOW_SHADOW_INSET));
            let view = cx.new(move |vcx| {
                MainView::new_with_layout(
                    initial_theme,
                    workspace.clone(),
                    persistence.clone(),
                    vcx,
                )
            });
            view.update(cx, |main_view, vcx| {
                main_view.observe_popup_parent(window, vcx);
                main_view.focus_initial_terminal(window, vcx);
            });
            let weak_view = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = weak_view.update(cx, |main_view, wcx| main_view.request_exit(window, wcx));
                false
            });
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
