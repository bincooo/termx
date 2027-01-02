//! Shell connection explorer.
//!
//! `term-explorer` owns the saved connection list, selection, favorites
//! and persistence. Transport credentials stay out of `ConnectionProfile`;
//! authentication is performed when a session opens. Profiles may
//! also be filed into flat user folders (persisted in the model);
//! a filed profile appears under its folder instead of its
//! transport group. Right-clicking a folder opens its context menu
//! (new session / new folder / duplicate / rename / delete), and
//! right-clicking a session row opens its own (open in a new
//! terminal / favorite / duplicate / rename / delete / properties).
//! Both menus bind to the main window's top layer through the cx
//! handle registry (`term_ui::modal`), escaping this panel. In the tree,
//! single-clicking a row toggles its selection and double-clicking
//! emits [`ExplorerEvent::OpenConnection`]. The **New** button emits
//! [`ExplorerEvent::NewConnectionRequested`] so the parent shell opens
//! the new-connection dialog (`shell::dialog::explorer_props_v`), which
//! saves back through [`ExplorerView::add_profile`]; that emits
//! [`ExplorerEvent::ConnectionAdded`] and the parent shell opens the
//! new profile as a terminal tab.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, Focusable, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window,
    canvas, div, point, px,
};
use term_explorer::{ConnectionDraft, ExplorerError, ExplorerModel, SessionFolder};
use term_i18n::i18n;
use term_persist::Store;
use term_terminal::{ConnectionProfile, TransportKind};
use term_ui::forms::{Input, InputEvent, TextInput};
use term_ui::layout::{LayoutExt, h_stack, v_stack};
use term_ui::menus::drag_preview;
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::{Theme as UiTheme, to_hsla};

use crate::shell::MainView;
use term_ui::modal::WindowHandleRegistry;

use crate::shell::MAIN_WINDOW_KEY;
use super::explorer_popup::{FloatingLayerBinding, MenuEntry, MenuItem};

/// Events emitted by the explorer to its parent shell.
#[derive(Clone, Debug)]
pub enum ExplorerEvent {
    /// A saved profile was requested to open.
    OpenConnection(ConnectionProfile),
    /// A new profile was validated, added to the saved list and
    /// persisted (by the new-connection dialog via `add_profile`).
    ConnectionAdded(ConnectionProfile),
    /// The **New** button (or a folder's "New session" menu item) was
    /// clicked; the parent shell should open the new-connection
    /// dialog, preselecting the folder when one is given.
    NewConnectionRequested(Option<String>),
    /// A saved profile's **Properties…** menu item was clicked; the
    /// parent shell opens the connection dialog in edit mode for
    /// this profile.
    EditConnectionRequested(ConnectionProfile),
}

impl EventEmitter<ExplorerEvent> for ExplorerView {}

/// Which tree group a header row toggles when clicked.
#[derive(Clone, PartialEq, Eq)]
enum GroupTarget {
    Root,
    Favorites,
    Transport(TransportKind),
    Folder(String),
}

/// Actions of the folder right-click menu, in display order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderMenuAction {
    NewSession,
    NewFolder,
    Duplicate,
    Rename,
    Delete,
}

/// Actions of the session-row right-click menu, in display order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileMenuAction {
    OpenNewTerminal,
    ToggleFavorite,
    Duplicate,
    Rename,
    Delete,
    Properties,
}

/// What is being dragged in the explorer tree.
#[derive(Clone)]
enum DragKind {
    Profile {
        id: String,
        name: String,
        transport: TransportKind,
    },
    Folder {
        id: String,
        name: String,
    },
}

/// In-flight tree drag: pending until the pointer moves past a small
/// threshold, then active with a validated drop-target key (`root`,
/// `transport:{n}` or `folder:{id}`).
struct DragState {
    kind: DragKind,
    start: Point<Pixels>,
    current: Point<Pixels>,
    active: bool,
    over: Option<String>,
}

fn new_editor(cx: &mut Context<ExplorerView>, digits: bool) -> Entity<TextInput> {
    cx.new(move |cx| {
        let mut editor = TextInput::new(cx);
        if digits {
            editor = editor.digits();
        }
        editor
    })
}

fn input_value(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).text().trim().to_owned()
}

fn transport_icon(kind: TransportKind) -> IconName {
    match kind {
        TransportKind::Tty => IconName::Terminal,
        TransportKind::Ssh | TransportKind::Tcp | TransportKind::Telnet => IconName::Server,
        TransportKind::Serial => IconName::Serial,
    }
}

/// Tree group heading for a transport (short forms, e.g. "Local").
fn group_label_key(kind: TransportKind) -> &'static str {
    match kind {
        TransportKind::Tty => "terminal.location.local",
        TransportKind::Ssh => "terminal.location.ssh",
        TransportKind::Tcp => "explorer.transport.tcp",
        TransportKind::Serial => "terminal.location.serial",
        TransportKind::Telnet => "explorer.transport.telnet",
    }
}

/// A scrollable, grouped list of saved profiles with live filtering.
pub struct ExplorerView {
    model: ExplorerModel,
    scroll: ScrollHandle,
    /// Live filter over profile names/endpoints.
    filter: Entity<TextInput>,
    /// Whether the root "Shell sessions" group is collapsed.
    root_collapsed: bool,
    /// Whether the Favorites group is collapsed.
    favorites_collapsed: bool,
    /// Transport groups the user collapsed in the tree.
    collapsed_groups: Vec<TransportKind>,
    /// User folders the user collapsed in the tree.
    collapsed_folders: Vec<String>,
    /// Last painted bounds of the explorer root, probed via canvas so
    /// right-click positions and the menu can be kept relative to it.
    root_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Folder currently renamed inline, if any.
    renaming_folder: Option<String>,
    /// Profile currently renamed inline, as (profile ID, tree
    /// instance) — the instance matters because a favorited profile
    /// is rendered twice (Favorites mirror + its real group).
    renaming_profile: Option<(String, String)>,
    /// In-flight drag (pending or active), if any.
    drag: Option<DragState>,
    /// Swallow the click synthesized by a drag release.
    suppress_click: bool,
    /// Painted bounds of every directory row, by drop-target key.
    drop_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Editor for the inline folder rename.
    rename_editor: Entity<TextInput>,
    /// Editor for the inline session rename.
    profile_rename_editor: Entity<TextInput>,
}

impl ExplorerView {
    /// Construct an in-memory explorer. The application can use
    /// [`ExplorerView::with_store`] to persist the list as well.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_store(None, cx)
    }

    /// Construct an explorer backed by the optional application store.
    pub fn with_store(store: Option<Store>, cx: &mut Context<Self>) -> Self {
        let model = ExplorerModel::new(store);
        let filter = new_editor(cx, false);
        let rename_editor = new_editor(cx, false);
        let profile_rename_editor = new_editor(cx, false);
        let view = Self {
            model,
            scroll: ScrollHandle::new(),
            filter,
            root_collapsed: false,
            favorites_collapsed: false,
            collapsed_groups: Vec::new(),
            collapsed_folders: Vec::new(),
            root_bounds: Rc::new(Cell::new(None)),
            renaming_folder: None,
            renaming_profile: None,
            rename_editor,
            profile_rename_editor,
            drag: None,
            suppress_click: false,
            drop_bounds: Rc::new(RefCell::new(HashMap::new())),
        };
        // Re-render on every filter edit so matching happens live.
        cx.subscribe(&view.filter, |_this, _emitter, event, cx| {
            if matches!(*event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        // Inline folder rename commits on Enter or focus loss.
        cx.subscribe(&view.rename_editor, |this, _emitter, event, cx| {
            if matches!(*event, InputEvent::Submit | InputEvent::Blur) {
                this.commit_rename(cx);
            }
        })
        .detach();
        // Inline session rename commits on Enter or focus loss.
        cx.subscribe(
            &view.profile_rename_editor,
            |this, _emitter, event, cx| {
                if matches!(*event, InputEvent::Submit | InputEvent::Blur) {
                    this.commit_profile_rename(cx);
                }
            },
        )
        .detach();
        view
    }

    /// Saved profiles in their display order.
    pub fn profiles(&self) -> &[ConnectionProfile] {
        self.model.profiles()
    }

    /// User folders in display order (for the dialog's folder select).
    pub fn folders(&self) -> &[SessionFolder] {
        self.model.folders()
    }

    /// Ask the parent shell to open the new-connection dialog,
    /// preselecting `folder_id` when one is given.
    fn request_new_connection(&mut self, folder_id: Option<String>, cx: &mut Context<Self>) {
        cx.emit(ExplorerEvent::NewConnectionRequested(folder_id));
    }

    /// Validate, add and persist a draft from the new-connection
    /// dialog, then emit [`ExplorerEvent::ConnectionAdded`] so the
    /// parent shell opens the new profile ("Save and connect").
    pub(crate) fn add_profile(
        &mut self,
        draft: ConnectionDraft,
        cx: &mut Context<Self>,
    ) -> Result<ConnectionProfile, ExplorerError> {
        let profile = self.model.add_connection(draft)?;
        cx.emit(ExplorerEvent::ConnectionAdded(profile.clone()));
        cx.notify();
        Ok(profile)
    }

    /// Validate and persist edits to an existing profile from its
    /// Properties dialog. Unlike `add_profile` this emits nothing:
    /// saving properties never opens a new terminal.
    pub(crate) fn update_profile(
        &mut self,
        id: String,
        draft: ConnectionDraft,
        cx: &mut Context<Self>,
    ) -> Result<ConnectionProfile, ExplorerError> {
        let profile = self.model.update_connection(&id, draft)?;
        cx.notify();
        Ok(profile)
    }

    fn open_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(profile) = self.model.select_profile(index) else {
            return;
        };
        cx.emit(ExplorerEvent::OpenConnection(profile));
        cx.notify();
    }

    /// Single-click selection toggle: select an unselected row, deselect
    /// the already-selected one. Opening is double-click only.
    fn toggle_profile_selection(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.model.toggle_profile(index).is_some() {
            cx.notify();
        }
    }

    fn toggle_root(&mut self, cx: &mut Context<Self>) {
        self.root_collapsed = !self.root_collapsed;
        cx.notify();
    }

    /// Star button: add/remove the profile from Favorites without
    /// changing the row selection.
    fn toggle_favorite_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.model.toggle_favorite(index).is_some() {
            cx.notify();
        }
    }

    fn toggle_favorites(&mut self, cx: &mut Context<Self>) {
        self.favorites_collapsed = !self.favorites_collapsed;
        cx.notify();
    }

    fn toggle_group(&mut self, kind: TransportKind, cx: &mut Context<Self>) {
        if let Some(position) = self
            .collapsed_groups
            .iter()
            .position(|collapsed| *collapsed == kind)
        {
            self.collapsed_groups.remove(position);
        } else {
            self.collapsed_groups.push(kind);
        }
        cx.notify();
    }

    fn toggle_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(position) = self.collapsed_folders.iter().position(|collapsed| collapsed == id) {
            self.collapsed_folders.remove(position);
        } else {
            self.collapsed_folders.push(id.to_owned());
        }
        cx.notify();
    }

    fn expand_folder(&mut self, id: &str) {
        self.collapsed_folders.retain(|collapsed| collapsed != id);
    }

    /// Open the directory context menu at a window-space right-click
    /// point by binding it to the main window's top layer: the main
    /// window handle is looked up by string key in the cx registry
    /// (`term_ui::menus`), so the menu is never clipped by
    /// this panel.
    fn open_folder_context_menu(
        &mut self,
        folder_id: Option<String>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = WindowHandleRegistry::handle_for(cx, MAIN_WINDOW_KEY)
            .and_then(|handle| handle.downcast::<MainView>())
        else {
            log::warn!("Explorer folder menu: no main window registered under {MAIN_WINDOW_KEY:?}");
            return;
        };
        let explorer = cx.weak_entity();
        let entries = Self::folder_menu_entries(&explorer, &folder_id);
        let binding = FloatingLayerBinding::new(position, entries);
        // `WindowHandle::update` cannot run inside the mouse-down
        // dispatch (the window is already taken from the app's
        // window slab then, so the update would fail with "window
        // not found"); defer the bind to the end of the current
        // update, before the next frame draws.
        cx.defer(move |cx| {
            if let Err(error) = handle.update(cx, |main, _window, main_cx| {
                main.bind_floating_layer(binding, main_cx);
            }) {
                log::warn!("Could not bind explorer folder menu to the main window: {error}");
            }
        });
    }

    /// Rows of the directory floating menu, built here by the owner
    /// (the floating layer in `explorer_popup` only draws and
    /// dispatches): each item's handler calls back into this view.
    fn folder_menu_entries(
        explorer: &WeakEntity<ExplorerView>,
        folder_id: &Option<String>,
    ) -> Vec<MenuEntry> {
        let items: [(FolderMenuAction, IconName, &str); 5] = [
            (FolderMenuAction::NewSession, IconName::Plus, "explorer.folder_new_session"),
            (
                FolderMenuAction::NewFolder,
                IconName::FolderPlus,
                "explorer.folder_new_folder",
            ),
            (FolderMenuAction::Duplicate, IconName::Copy, "explorer.folder_duplicate"),
            (FolderMenuAction::Rename, IconName::Rename, "explorer.folder_rename"),
            (FolderMenuAction::Delete, IconName::Trash, "explorer.folder_delete"),
        ];
        let mut entries = Vec::new();
        for (index, (action, icon, key)) in items.iter().enumerate() {
            let action = *action;
            let icon = *icon;
            if index == 2 {
                entries.push(MenuEntry::Separator);
            }
            // Built-in groups only support creating: Duplicate,
            // Rename and Delete stay disabled there.
            let enabled = folder_id.is_some()
                || matches!(action, FolderMenuAction::NewSession | FolderMenuAction::NewFolder);
            let item_explorer = explorer.clone();
            let item_folder_id = folder_id.clone();
            entries.push(MenuEntry::Item(MenuItem::new(
                Some(icon),
                i18n(key).to_owned(),
                enabled,
                Rc::new(move |window, cx| {
                    let _ = item_explorer.update(cx, |view, view_cx| {
                        view.folder_menu_action(
                            item_folder_id.clone(),
                            action,
                            &mut *window,
                            view_cx,
                        )
                    });
                }),
            )));
        }
        entries
    }

    fn create_folder(
        &mut self,
        parent_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self
            .model
            .add_folder(i18n("explorer.folder_new_default"), parent_id.as_deref());
        if let Some(parent) = &parent_id {
            self.expand_folder_chain(parent);
        }
        self.expand_folder(&folder.id);
        self.begin_rename(&folder.id, window, cx);
    }

    /// Start renaming a folder inline in its tree row.
    fn begin_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Finish any session rename first — one inline editor at a time.
        self.commit_profile_rename(cx);
        let Some(folder) = self.model.folders().iter().find(|folder| folder.id == id) else {
            return;
        };
        let name = folder.name.clone();
        self.rename_editor
            .update(cx, move |editor, cx| editor.set_text(&name, cx));
        self.renaming_folder = Some(id.to_owned());
        self.expand_folder(id);
        self.rename_editor.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Commit the inline rename (blank input keeps the old name).
    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.renaming_folder.take() else {
            return;
        };
        let name = input_value(&self.rename_editor, cx);
        self.model.rename_folder(&id, &name);
        cx.notify();
    }

    fn folder_menu_action(
        &mut self,
        folder_id: Option<String>,
        action: FolderMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            FolderMenuAction::NewSession => {
                self.request_new_connection(folder_id, cx);
            }
            FolderMenuAction::NewFolder => self.create_folder(folder_id, window, cx),
            // Built-in groups have no folder to act on; their menu
            // rows for these actions are disabled.
            FolderMenuAction::Duplicate => {
                if let Some(id) = &folder_id
                    && let Some(folder) = self.model.duplicate_folder(id)
                {
                    self.expand_folder(&folder.id);
                }
                cx.notify();
            }
            FolderMenuAction::Rename => {
                if let Some(id) = &folder_id {
                    self.begin_rename(id, window, cx);
                }
            }
            FolderMenuAction::Delete => {
                if let Some(id) = &folder_id {
                    self.model.delete_folder(id);
                    self.collapsed_folders.retain(|collapsed| collapsed != id);
                    if self.renaming_folder.as_deref() == Some(id.as_str()) {
                        self.renaming_folder = None;
                    }
                    cx.notify();
                }
            }
        }
    }

    /// Display-order index of a profile by ID.
    fn profile_index(&self, id: &str) -> Option<usize> {
        self.model.profiles().iter().position(|profile| profile.id == id)
    }

    /// Open the session-row context menu at a window-space
    /// right-click point by binding it to the main window's top
    /// layer through the cx registry (see `open_folder_context_menu`).
    /// Right-clicking also selects the row (without toggling off an
    /// already-selected one), like a desktop file explorer.
    fn open_profile_context_menu(
        &mut self,
        profile_id: String,
        instance: String,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.model.selected_id() != Some(profile_id.as_str())
            && let Some(index) = self.profile_index(&profile_id)
        {
            let _ = self.model.select_profile(index);
        }
        let Some(handle) = WindowHandleRegistry::handle_for(cx, MAIN_WINDOW_KEY)
            .and_then(|handle| handle.downcast::<MainView>())
        else {
            log::warn!("Explorer session menu: no main window registered under {MAIN_WINDOW_KEY:?}");
            cx.notify();
            return;
        };
        let explorer = cx.weak_entity();
        let entries = self.profile_menu_entries(&explorer, &profile_id, &instance);
        let binding = FloatingLayerBinding::new(position, entries);
        // Deferred for the same reason as in `open_folder_context_menu`:
        // the window cannot be re-entered during mouse-down dispatch.
        cx.defer(move |cx| {
            if let Err(error) = handle.update(cx, |main, _window, main_cx| {
                main.bind_floating_layer(binding, main_cx);
            }) {
                log::warn!("Could not bind explorer session menu to the main window: {error}");
            }
        });
        cx.notify();
    }

    /// Rows of the session floating menu, built here by the owner
    /// (see `folder_menu_entries`). The favorite item reads "Remove
    /// from favorites" when the profile is already favorited.
    fn profile_menu_entries(
        &self,
        explorer: &WeakEntity<ExplorerView>,
        profile_id: &str,
        instance: &str,
    ) -> Vec<MenuEntry> {
        let favorite = self.model.is_favorite(profile_id);
        let items: [(ProfileMenuAction, IconName, &str); 6] = [
            (
                ProfileMenuAction::OpenNewTerminal,
                IconName::Terminal,
                "explorer.profile_open_terminal",
            ),
            (
                ProfileMenuAction::ToggleFavorite,
                if favorite {
                    IconName::StarFilled
                } else {
                    IconName::Star
                },
                if favorite {
                    "explorer.profile_remove_favorite"
                } else {
                    "explorer.profile_add_favorite"
                },
            ),
            (
                ProfileMenuAction::Duplicate,
                IconName::Copy,
                "explorer.profile_duplicate",
            ),
            (
                ProfileMenuAction::Rename,
                IconName::Rename,
                "explorer.profile_rename",
            ),
            (
                ProfileMenuAction::Delete,
                IconName::Trash,
                "explorer.profile_delete",
            ),
            (
                ProfileMenuAction::Properties,
                IconName::Settings,
                "explorer.profile_properties",
            ),
        ];
        let mut entries = Vec::new();
        for (index, (action, icon, key)) in items.iter().enumerate() {
            let action = *action;
            let icon = *icon;
            if index == 2 || index == 5 {
                entries.push(MenuEntry::Separator);
            }
            let item_explorer = explorer.clone();
            let item_profile_id = profile_id.to_owned();
            let item_instance = instance.to_owned();
            entries.push(MenuEntry::Item(MenuItem::new(
                Some(icon),
                i18n(key).to_owned(),
                true,
                Rc::new(move |window, cx| {
                    let _ = item_explorer.update(cx, |view, view_cx| {
                        view.profile_menu_action(
                            item_profile_id.clone(),
                            item_instance.clone(),
                            action,
                            &mut *window,
                            view_cx,
                        )
                    });
                }),
            )));
        }
        entries
    }

    /// Start renaming a session inline in its tree row.
    fn begin_profile_rename(
        &mut self,
        id: &str,
        instance: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Finish any folder rename first — one inline editor at a time.
        self.commit_rename(cx);
        let Some(profile) = self.model.profiles().iter().find(|profile| profile.id == id) else {
            return;
        };
        let name = profile.name.clone();
        self.profile_rename_editor
            .update(cx, move |editor, cx| editor.set_text(&name, cx));
        self.renaming_profile = Some((id.to_owned(), instance.to_owned()));
        self.profile_rename_editor
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    /// Commit the inline session rename (blank input keeps the old name).
    fn commit_profile_rename(&mut self, cx: &mut Context<Self>) {
        let Some((id, _instance)) = self.renaming_profile.take() else {
            return;
        };
        let name = input_value(&self.profile_rename_editor, cx);
        self.model.rename_profile(&id, &name);
        cx.notify();
    }

    fn profile_menu_action(
        &mut self,
        profile_id: String,
        instance: String,
        action: ProfileMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.profile_index(&profile_id) else {
            cx.notify();
            return;
        };
        match action {
            ProfileMenuAction::OpenNewTerminal => self.open_profile(index, cx),
            ProfileMenuAction::ToggleFavorite => self.toggle_favorite_profile(index, cx),
            ProfileMenuAction::Duplicate => {
                if let Some(copy) = self.model.duplicate_profile(&profile_id)
                    && let Some(copy_index) = self.profile_index(&copy.id)
                {
                    // Land on the copy so the result of the action is visible.
                    let _ = self.model.select_profile(copy_index);
                }
                cx.notify();
            }
            ProfileMenuAction::Rename => {
                self.begin_profile_rename(&profile_id, &instance, window, cx)
            }
            ProfileMenuAction::Delete => {
                if self
                    .renaming_profile
                    .as_ref()
                    .is_some_and(|(renaming, _)| renaming == &profile_id)
                {
                    self.renaming_profile = None;
                }
                self.model.delete_profile(index);
                cx.notify();
            }
            ProfileMenuAction::Properties => {
                if let Some(profile) = self.model.profiles().get(index).cloned() {
                    cx.emit(ExplorerEvent::EditConnectionRequested(profile));
                }
            }
        }
    }

    fn begin_drag(&mut self, kind: DragKind, position: Point<Pixels>) {
        self.drag = Some(DragState {
            kind,
            start: position,
            current: position,
            active: false,
            over: None,
        });
    }

    fn handle_drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.current = event.position;
        if !drag.active {
            let dx = f32::from(event.position.x) - f32::from(drag.start.x);
            let dy = f32::from(event.position.y) - f32::from(drag.start.y);
            drag.active = dx * dx + dy * dy > 16.0;
        }
        let (current, kind, active) = (drag.current, drag.kind.clone(), drag.active);
        let over = active.then(|| self.drop_target_at(current, &kind)).flatten();
        if let Some(drag) = &mut self.drag
            && drag.active
        {
            drag.over = over;
        }
        cx.notify();
    }

    fn handle_drag_up(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.active {
            if let Some(key) = &drag.over {
                self.apply_drop(&drag.kind, key);
            }
            // The release also synthesizes a click on the row under
            // the cursor; swallow it so drop targets don't toggle.
            self.suppress_click = true;
        }
        cx.notify();
    }

    fn drop_target_at(&self, position: Point<Pixels>, kind: &DragKind) -> Option<String> {
        let bounds = self.drop_bounds.borrow();
        for (key, row_bounds) in bounds.iter() {
            if row_bounds.contains(&position) && self.drop_valid(kind, key) {
                return Some(key.clone());
            }
        }
        None
    }

    fn drop_valid(&self, kind: &DragKind, key: &str) -> bool {
        match kind {
            DragKind::Profile {
                id, transport, ..
            } => {
                let Some(profile) = self.model.profiles().iter().find(|p| &p.id == id) else {
                    return false;
                };
                if key == "root" {
                    return profile.folder_id.is_some();
                }
                if let Some(folder) = key.strip_prefix("folder:") {
                    return profile.folder_id.as_deref() != Some(folder);
                }
                if let Some(index) = key.strip_prefix("transport:")
                    && let Ok(index) = index.parse::<usize>()
                {
                    // Dropping on its own transport group files the
                    // profile back to the top level.
                    return TransportKind::ALL.get(index) == Some(transport)
                        && profile.folder_id.is_some();
                }
                false
            }
            DragKind::Folder { id, .. } => {
                if key == "root" {
                    return self
                        .model
                        .folders()
                        .iter()
                        .find(|folder| &folder.id == id)
                        .and_then(|folder| folder.parent_id.as_ref())
                        .is_some();
                }
                if let Some(folder) = key.strip_prefix("folder:") {
                    return self.model.can_move_folder_into(id, folder);
                }
                false
            }
        }
    }

    fn apply_drop(&mut self, kind: &DragKind, key: &str) {
        match kind {
            DragKind::Profile { id, .. } => {
                let folder = key.strip_prefix("folder:").map(str::to_owned);
                self.model.move_profile_into(id, folder.as_deref());
                if let Some(folder) = &folder {
                    self.expand_folder_chain(folder);
                }
            }
            DragKind::Folder { id, .. } => {
                let parent = key.strip_prefix("folder:").map(str::to_owned);
                if key == "root" || parent.is_some() {
                    self.model.move_folder_into(id, parent.as_deref());
                }
                if let Some(parent) = &parent {
                    self.expand_folder_chain(parent);
                }
            }
        }
    }

    /// Expand a folder and every ancestor so a drop target (or a
    /// freshly created folder) is visible.
    fn expand_folder_chain(&mut self, id: &str) {
        let mut current = Some(id.to_owned());
        while let Some(folder_id) = current {
            self.collapsed_folders
                .retain(|collapsed| collapsed != &folder_id);
            current = self
                .model
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
                .and_then(|folder| folder.parent_id.clone());
        }
    }

    /// Collapsible tree group header with a right-aligned count; clicking
    /// it toggles the group named by `target`.
    fn group_row(
        &self,
        id: SharedString,
        label: String,
        count: usize,
        expanded: bool,
        indent: f32,
        target: GroupTarget,
        drop_key: Option<String>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let ui = UiTheme::get(cx).ui;
        let host = cx.weak_entity();
        // The click handler owns a clone; `target` itself is still
        // needed below for the rename check and the folder menu.
        let click_target = target.clone();
        let folder_drag_label = label.clone();
        let is_drop_target = match (&drop_key, &self.drag) {
            (Some(key), Some(drag)) => drag.over.as_deref() == Some(key.as_str()),
            _ => false,
        };
        let row = div()
            .id(id)
            .relative()
            .w_full()
            .h(px(28.0))
            .flex_shrink_0()
            .pl(px(indent))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .bg(if is_drop_target {
                to_hsla(ui.active)
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(to_hsla(ui.hover)))
            .on_click(move |_, _, app| {
                let _ = host.update(app, |this, cx| {
                    if this.suppress_click {
                        this.suppress_click = false;
                        return;
                    }
                    match &click_target {
                        GroupTarget::Root => this.toggle_root(cx),
                        GroupTarget::Favorites => this.toggle_favorites(cx),
                        GroupTarget::Transport(kind) => this.toggle_group(*kind, cx),
                        GroupTarget::Folder(id) => {
                            // Clicks into the inline rename editor must not
                            // collapse the row being renamed.
                            if this.renaming_folder.as_deref() != Some(id.as_str()) {
                                this.toggle_folder(id, cx);
                            }
                        }
                    }
                });
            })
            .child(tinted_icon(
                if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                },
                13.0,
                to_hsla(ui.muted),
            ))
            .child(
                if matches!(&target, GroupTarget::Folder(id) if self.renaming_folder.as_deref() == Some(id.as_str()))
                {
                    Input::new("explorer-folder-rename", &self.rename_editor)
                        .flex_1()
                        .min_w_0()
                        .into_any_element()
                } else {
                    div()
                        .ui_text(12.0, ui.ink)
                        .child(label)
                        .into_any_element()
                },
            )
            .child(div().flex_1())
            .child(
                div()
                    .ui_text(11.0, ui.muted)
                    .flex_shrink_0()
                    .child(count.to_string()),
            )
            .child(
                if let Some(key) = &drop_key {
                    let bounds_map = self.drop_bounds.clone();
                    let key = key.clone();
                    canvas(
                        move |bounds, _window, _cx| {
                            bounds_map.borrow_mut().insert(key.clone(), bounds);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .into_any_element()
                } else {
                    div().into_any_element()
                },
            );
        // Every directory row (built-in groups and user folders)
        // carries the right-click context menu.
        let folder_id = match &target {
            GroupTarget::Folder(id) => Some(id.clone()),
            _ => None,
        };
        let menu_host = cx.weak_entity();
        let row = row.on_mouse_down(
            MouseButton::Right,
            move |event: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                let _ = menu_host.update(cx, |this, cx| {
                    this.open_folder_context_menu(folder_id.clone(), event.position, cx);
                });
            },
        );
        // Folders themselves are draggable onto other directories.
        let row = if let GroupTarget::Folder(id) = &target {
            let drag_id = id.clone();
            row.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    if this.renaming_folder.as_deref() != Some(drag_id.as_str()) {
                        this.begin_drag(
                            DragKind::Folder {
                                id: drag_id.clone(),
                                name: folder_drag_label.clone(),
                            },
                            event.position,
                        );
                    }
                }),
            )
        } else {
            row
        };
        row.into_any_element()
    }

    /// Sections for a folder subtree: the folder row, then (when
    /// expanded) its subfolders and the profiles filed directly in
    /// it. The count badge includes descendant folders' profiles.
    fn folder_sections(
        &self,
        folder: &SessionFolder,
        depth: usize,
        filtered: &[(usize, &ConnectionProfile)],
        filtering: bool,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut out = Vec::new();
        let folder_id = folder.id.clone();
        let items: Vec<(usize, &ConnectionProfile)> = filtered
            .iter()
            .filter(|(_, profile)| profile.folder_id.as_deref() == Some(folder_id.as_str()))
            .map(|(index, profile)| (*index, *profile))
            .collect();
        let children: Vec<&SessionFolder> = self
            .model
            .folders()
            .iter()
            .filter(|candidate| candidate.parent_id.as_deref() == Some(folder_id.as_str()))
            .collect();
        if filtering && items.is_empty() && children.is_empty() {
            return out;
        }
        let subtree = self.model.descendant_folder_ids(&folder_id);
        let count = filtered
            .iter()
            .filter(|(_, profile)| {
                profile
                    .folder_id
                    .as_deref()
                    .is_some_and(|folder| subtree.contains(folder))
            })
            .count();
        let expanded = filtering || !self.collapsed_folders.contains(&folder_id);
        let indent = 32.0 + depth as f32 * 24.0;
        out.push(self.group_row(
            SharedString::from(format!("explorer-group-folder-{folder_id}")),
            folder.name.clone(),
            count,
            expanded,
            indent,
            GroupTarget::Folder(folder_id.clone()),
            Some(format!("folder:{folder_id}")),
            cx,
        ));
        if expanded {
            for child in children {
                out.extend(self.folder_sections(child, depth + 1, filtered, filtering, cx));
            }
            for (index, profile) in items {
                out.push(self.connection_row(
                    index,
                    "folder",
                    56.0 + depth as f32 * 24.0,
                    profile,
                    cx,
                ));
            }
        }
        out
    }

    /// One saved connection leaf: transport icon, name, and a favorite
    /// star on the right, aligned with the group counts. Single click
    /// toggles selection; double-click opens the connection.
    /// `instance` keeps element IDs unique when the same profile also
    /// appears under Favorites.
    fn connection_row(
        &self,
        index: usize,
        instance: &str,
        indent: f32,
        profile: &ConnectionProfile,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let ui = UiTheme::get(cx).ui;
        let selected = self.model.selected_id() == Some(profile.id.as_str());
        // Rows under Favorites carry no bright background even when
        // selected (the accent icon color still marks the selection);
        // elsewhere the selected row keeps its hover-toned band.
        let background = if selected && instance != "fav" {
            to_hsla(ui.hover)
        } else {
            gpui::transparent_black()
        };
        let icon_ink = if selected {
            ui.accent_online
        } else {
            ui.icon_session
        };
        let favorite = self.model.is_favorite(&profile.id);
        let star_host = cx.weak_entity();
        // Right-aligned in its box so the star's right edge lines up with
        // the group counts above (both at the row's right padding inset).
        let star = div()
            .id(SharedString::from(format!(
                "explorer-favorite-{instance}-{index}"
            )))
            .w(px(24.0))
            .h(px(24.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .cursor_pointer()
            .hover(|s| s.bg(to_hsla(ui.hover)))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = star_host.update(cx, |this, cx| {
                    if this.suppress_click {
                        this.suppress_click = false;
                        return;
                    }
                    this.toggle_favorite_profile(index, cx)
                });
            })
            .child(tinted_icon(
                if favorite {
                    IconName::StarFilled
                } else {
                    IconName::Star
                },
                14.0,
                to_hsla(if favorite { ui.accent_online } else { ui.muted }),
            ));
        let click_profile_id = profile.id.clone();
        let click_instance = instance.to_owned();
        let menu_profile_id = profile.id.clone();
        let menu_instance = instance.to_owned();
        let menu_host = cx.weak_entity();
        let drag_profile = DragKind::Profile {
            id: profile.id.clone(),
            name: profile.name.clone(),
            transport: profile.transport,
        };
        let row = div()
            .id(SharedString::from(format!("explorer-row-{instance}-{index}")))
            .w_full()
            .h(px(28.0))
            .flex_shrink_0()
            .pl(px(indent))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .bg(background)
            .hover(|s| s.bg(to_hsla(ui.hover)))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    if this.suppress_click {
                        this.suppress_click = false;
                        return;
                    }
                    // Clicks into the inline rename editor must not
                    // reselect/toggle the row being renamed.
                    if this
                        .renaming_profile
                        .as_ref()
                        .is_some_and(|(id, inst)| id == &click_profile_id && inst == &click_instance)
                    {
                        return;
                    }
                    if event.click_count() > 1 {
                        this.open_profile(index, cx);
                    } else {
                        this.toggle_profile_selection(index, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    let renaming_this = matches!(
                        &drag_profile,
                        DragKind::Profile { id, .. }
                            if this
                                .renaming_profile
                                .as_ref()
                                .is_some_and(|(renaming, _)| renaming == id)
                    );
                    if !renaming_this {
                        this.begin_drag(drag_profile.clone(), event.position);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                move |event: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    let _ = menu_host.update(cx, |this, cx| {
                        this.open_profile_context_menu(
                            menu_profile_id.clone(),
                            menu_instance.clone(),
                            event.position,
                            cx,
                        );
                    });
                },
            )
            .child(tinted_icon(
                transport_icon(profile.transport),
                15.0,
                to_hsla(icon_ink),
            ))
            .child(
                if self.renaming_profile.as_ref().is_some_and(|(id, inst)| {
                    id == &profile.id && inst == instance
                }) {
                    Input::new("explorer-profile-rename", &self.profile_rename_editor)
                        .flex_1()
                        .min_w_0()
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .ui_text(12.0, ui.ink)
                        .ellipsis_line()
                        .child(profile.name.clone())
                        .into_any_element()
                },
            );
        row.child(star).into_any_element()
    }


}

impl Render for ExplorerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = UiTheme::get(cx).ui;
        let scroll = self.scroll.clone();

        // Live filter over profile names and endpoints. While filtering,
        // every group is shown expanded so matches are never hidden.
        let query = input_value(&self.filter, cx).trim().to_lowercase();
        let filtering = !query.is_empty();
        let filtered: Vec<(usize, &ConnectionProfile)> = self
            .model
            .profiles()
            .iter()
            .enumerate()
            .filter(|(_, profile)| {
                query.is_empty()
                    || profile.name.to_lowercase().contains(&query)
                    || profile.endpoint().to_lowercase().contains(&query)
            })
            .collect();

        // New button: asks the parent shell to open the
        // new-connection dialog (see `shell::dialog::explorer_props_v`).
        let new_button = div()
            .id("explorer-new")
            .h(px(28.0))
            .flex_shrink_0()
            .px(px(6.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .hover(|s| s.bg(to_hsla(ui.hover)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.request_new_connection(None, cx);
            }))
            .child(tinted_icon(IconName::Plus, 13.0, to_hsla(ui.muted)))
            .child(
                div()
                    .ui_text(12.0, ui.ink)
                    .child(i18n("explorer.new").to_owned()),
            );

        let header = h_stack()
            .w_full()
            .flex_shrink_0()
            .px(px(6.0))
            .py(px(4.0))
            .gap(px(4.0))
            .child(
                Input::new("explorer-filter", &self.filter)
                    .placeholder(i18n("explorer.filter_placeholder").to_owned())
                    .filter_surface()
                    .flex_1()
                    .min_w_0(),
            )
            .child(new_button);

        let mut sections: Vec<gpui::AnyElement> = Vec::new();
        if self.model.profiles().is_empty() {
            sections.push(
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(16.0))
                    .ui_text(11.0, ui.muted)
                    .child(i18n("explorer.empty"))
                    .into_any_element(),
            );
        } else if filtered.is_empty() {
            sections.push(
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(16.0))
                    .ui_text(11.0, ui.muted)
                    .child(i18n("explorer.no_matches"))
                    .into_any_element(),
            );
        } else {
            let root_expanded = filtering || !self.root_collapsed;
            // Favorites is a top-level directory above Shell sessions,
            // mirroring favorited profiles from every transport group.
            // It is hidden entirely while empty and independent of the
            // root group's collapsed state.
            let favorite_items: Vec<(usize, &ConnectionProfile)> = filtered
                .iter()
                .filter(|(_, profile)| self.model.is_favorite(&profile.id))
                .map(|(index, profile)| (*index, *profile))
                .collect();
            if !favorite_items.is_empty() {
                let favorites_expanded = filtering || !self.favorites_collapsed;
                sections.push(self.group_row(
                    SharedString::from("explorer-group-favorites"),
                    i18n("explorer.favorites").to_owned(),
                    favorite_items.len(),
                    favorites_expanded,
                    8.0,
                    GroupTarget::Favorites,
                    None,
                    cx,
                ));
                if favorites_expanded {
                    for (index, profile) in favorite_items {
                        sections.push(self.connection_row(index, "fav", 32.0, profile, cx));
                    }
                }
            }
            sections.push(self.group_row(
                SharedString::from("explorer-group-root"),
                i18n("explorer.connections").to_owned(),
                filtered.len(),
                root_expanded,
                8.0,
                GroupTarget::Root,
                Some("root".to_owned()),
                cx,
            ));
            if root_expanded {
                for (kind_index, kind) in TransportKind::ALL.iter().enumerate() {
                    let kind = *kind;
                    let group_items: Vec<(usize, &ConnectionProfile)> = filtered
                        .iter()
                        .filter(|(_, profile)| {
                            profile.transport == kind && profile.folder_id.is_none()
                        })
                        .map(|(index, profile)| (*index, *profile))
                        .collect();
                    if group_items.is_empty() {
                        continue;
                    }
                    let expanded = filtering || !self.collapsed_groups.contains(&kind);
                    sections.push(self.group_row(
                        SharedString::from(format!("explorer-group-{kind_index}")),
                        i18n(group_label_key(kind)).to_owned(),
                        group_items.len(),
                        expanded,
                        32.0,
                        GroupTarget::Transport(kind),
                        Some(format!("transport:{kind_index}")),
                        cx,
                    ));
                    if expanded {
                        for (index, profile) in group_items {
                            sections.push(self.connection_row(index, "group", 56.0, profile, cx));
                        }
                    }
                }
                // User folders (recursive): filed profiles appear
                // here instead of their transport group. Empty
                // folders stay visible (unless filtering) so a
                // just-created one can be named.
                for folder in self
                    .model
                    .folders()
                    .iter()
                    .filter(|folder| folder.parent_id.is_none())
                {
                    sections.extend(self.folder_sections(folder, 0, &filtered, filtering, cx));
                }
            }
        }
        let root_bounds = self.root_bounds.clone();
        let mut root = div()
            .id("shell-explorer")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(to_hsla(ui.panel))
            .on_mouse_move(
                cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.handle_drag_move(event, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _, cx| this.handle_drag_up(cx)),
            )
            .child(header)
            .child(
                div()
                    .id("shell-explorer-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(v_stack().w_full().children(sections)),
            )
            .child(
                canvas(
                    move |bounds, _window, _cx| root_bounds.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        if let Some(drag) = &self.drag {
            if drag.active {
                let (origin_x, origin_y) = self
                    .root_bounds
                    .get()
                    .map(|bounds| (f32::from(bounds.origin.x), f32::from(bounds.origin.y)))
                    .unwrap_or((0.0, 0.0));
                let (label, icon) = match &drag.kind {
                    DragKind::Profile {
                        name, transport, ..
                    } => (name.clone(), transport_icon(*transport)),
                    DragKind::Folder { name, .. } => (name.clone(), IconName::FolderFilled),
                };
                let cursor = point(
                    px(f32::from(drag.current.x) - origin_x),
                    px(f32::from(drag.current.y) - origin_y),
                );
                root = root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(drag_preview(cursor, label, icon, cx)),
                );
            }
        }
        root
    }
}
