//! `About TermX` dialog window.
//!
//! Opened from the Help menu (`Help → About TermX...`). The window is a
//! native client-decorated surface built from the shared
//! [`term_ui::modal::Dialog`] shell; this view owns only the application
//! information content and the close action.
//!
//! Layout reference: the category/title bar stays fixed at the top and the
//! action footer stays fixed at the bottom; the body between them is a
//! self-contained scroll region owned by the `Dialog` shell, so content
//! scrolls only when the window shrinks below its natural size.

use gpui::{
    App, Bounds, Context, FocusHandle, IntoElement, ParentElement, Pixels, Render, Styled, Window,
    WindowOptions, div, px, size,
};
use term_i18n::i18n;
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::layout::{LayoutExt, h_stack, v_stack};
use term_ui::modal::{Dialog, dialog_window_bounds, dialog_window_options};
use term_ui::shell::{
    WindowResizeHandles, apply_shadow_margins, window_root_with_inset,
};
use term_ui::theme::{Theme, to_hsla};

use term_ui::modal::WindowHandleRegistry;

use crate::shell::ABOUT_WINDOW_KEY;
use crate::shell::WINDOW_SHADOW_INSET;

/// Total width of the About window, including the client-side shadow inset.
const ABOUT_WINDOW_WIDTH: f32 = 520.0;
/// Total height of the About window, including the client-side shadow inset.
const ABOUT_WINDOW_HEIGHT: f32 = 420.0;
/// Minimum width the About window can be resized to.
const ABOUT_WINDOW_MIN_WIDTH: f32 = 360.0;
/// Minimum height the About window can be resized to.
const ABOUT_WINDOW_MIN_HEIGHT: f32 = 300.0;

/// Build the native window options for the `About TermX` window: centered
/// on the parent window bounds (or the primary display when the parent
/// bounds are unknown), as a modal dialog bound to the focused parent
/// window via [`dialog_window_options`].
pub(in crate::shell) fn with_about_options(
    parent_bounds: Option<Bounds<Pixels>>,
    cx: &App,
) -> WindowOptions {
    let bounds = dialog_window_bounds(parent_bounds, ABOUT_WINDOW_WIDTH, ABOUT_WINDOW_HEIGHT, cx);
    dialog_window_options(
        i18n("dialog.about.title"),
        bounds,
        size(px(ABOUT_WINDOW_MIN_WIDTH), px(ABOUT_WINDOW_MIN_HEIGHT)),
        "termx",
    )
}

/// View backing the `About TermX` window.
pub struct AboutView {
    focus_handle: FocusHandle,
}

impl AboutView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
        }
    }

    /// Body between the fixed title bar and footer: a name + version
    /// heading, hairline-separated detail rows, and a sunken description
    /// panel, mirroring the reference design. The `Dialog` shell hosts
    /// these in its self-contained scroll region, which owns the insets
    /// and the shared gap — content scrolls when the window shrinks.
    fn content_body(cx: &App) -> [gpui::Div; 3] {
        let ui = Theme::get(cx).ui;
        let heading = h_stack()
            .items_start()
            .gap(px(10.0))
            .pb(px(2.0))
            .child(
                div()
                    .ui_text(24.0, ui.ink)
                    .child(i18n("dialog.about.name")),
            )
            .child(
                div()
                    .pt(px(6.0))
                    .ui_text(12.0, ui.muted)
                    .child(env!("CARGO_PKG_VERSION")),
            );
        // Rows grouped so the shared gap only wraps the whole block; the
        // trailing padding keeps the hairlines clear of the description
        // box (no background, so padding acts as spacing).
        let detail_rows = v_stack()
            .w_full()
            .pb(px(2.0))
            .child(Self::info_row(
                cx,
                &i18n("dialog.about.version"),
                env!("CARGO_PKG_VERSION"),
            ))
            .child(Self::info_row(
                cx,
                &i18n("dialog.about.platform"),
                std::env::consts::OS,
            ))
            .child(Self::info_row(
                cx,
                &i18n("dialog.about.architecture"),
                std::env::consts::ARCH,
            ))
            .child(Self::info_row(
                cx,
                &i18n("dialog.about.license"),
                "Apache-2.0 OR MIT",
            ));
        let description = div()
            .w_full()
            .bg(to_hsla(ui.panel_2))
            .border_1()
            .border_color(to_hsla(ui.line))
            .px(px(16.0))
            .py(px(12.0))
            .child(
                div()
                    .ui_text(13.0, ui.muted)
                    .child(i18n("dialog.about.tagline")),
            );
        [heading, detail_rows, description]
    }

    /// One label/value row with a hairline rule below; the label column is
    /// fixed-width so every value starts at the same offset.
    fn info_row(cx: &App, label: &str, value: &str) -> gpui::Div {
        let ui = Theme::get(cx).ui;
        h_stack()
            .w_full()
            .items_start()
            .py(px(8.0))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .child(
                div()
                    .w(px(110.0))
                    .flex_shrink_0()
                    .ui_text(13.0, ui.muted)
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ui_text(13.0, ui.ink)
                    .child(value.to_owned()),
            )
    }
}

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Theme::get(cx).ui;
        let (left, right, top, bottom) = apply_shadow_margins(window, WINDOW_SHADOW_INSET);

        let dialog = Dialog::window(
            "dialog-about",
            i18n("dialog.about.category"),
            i18n("dialog.about.title"),
        )
        .custom_chrome(true)
        .escape_closes(true)
        .focus(self.focus_handle.clone())
        .on_close(|window, cx| {
            WindowHandleRegistry::unregister_window(cx, ABOUT_WINDOW_KEY);
            window.remove_window();
        })
        .children(Self::content_body(cx))
        .action(
            Button::new("dialog-about-ok", ButtonVariant::Primary)
                .child(i18n("dialog.about.ok"))
                .on_click(|_, window, cx| {
                    WindowHandleRegistry::unregister_window(cx, ABOUT_WINDOW_KEY);
                    window.remove_window()
                }),
        );

        window_root_with_inset(dialog, left, right, top, bottom, &ui)
            // Edge/corner resize bands over the transparent shadow margin,
            // as the main window mounts them; this dialog docks no panels.
            .child(WindowResizeHandles {
                thin_left: false,
                thin_right: false,
                shadow_inset: WINDOW_SHADOW_INSET,
            })
    }
}
