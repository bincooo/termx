//! 滚动句柄子状态：各面板的 `ScrollHandle` 与滚动辅助状态。
//!
//! 从 `MainView` 中抽出，减少 `MainView` 的字段数量。

use std::cell::Cell;

use gpui::ScrollHandle;

/// 面板滚动句柄集合。由 `MainView` 持有。
pub(crate) struct ScrollState {
    pub(crate) status_workspace_scroll: ScrollHandle,
    pub(crate) status_workspace_active: Cell<Option<usize>>,
}

impl ScrollState {
    pub(crate) fn new() -> Self {
        Self {
            status_workspace_scroll: ScrollHandle::new(),
            status_workspace_active: Cell::new(None),
        }
    }
}
