# MetroTerm 事件使用范式

> 本文件规定工作台事件的统一接入方式：所有事件经 `crates/term-ui/src/event/` 的通用管线与注册器路由，业务 crate 只实现细小接口并保留业务决策。架构分层见 [`rules/ARCHITECTURE.md`](ARCHITECTURE.md)，构建与验证命令见 [`rules/BUILD_AND_TEST.md`](BUILD_AND_TEST.md)。

## 1. 基本原则

1. **通用事件 plumbing 只属于 `term-ui` 的 `event/` 目录**，不得与任何具体面板、控件字段或业务状态耦合。`event/` 内的类型只认识通用概念：事件值、选区偏移、marked 范围、`Outcome`。
2. **业务 crate 只持有决策**：哪个字段处于活动状态、Escape/Enter 具体做什么、校验、Host 回调、业务状态本身。
3. **注册是唯一接线方式**：组件之间不直接调用彼此的事件处理函数。发射方只发布事件（`dispatch`），处理方按注册顺序接收；谁处理、顺序如何，是注册器的事。
4. **文本编辑是值级引擎**：`TextField` 只操作 `String` 与偏移，不认识字段、焦点、视图。控件只在组合点把自己的字段映射给它。

## 2. 模块地图

| 文件 | 职责 |
|---|---|
| `core.rs` | 与控件无关的 `Outcome::{Handled, Ignored}` |
| `registrar.rs` | `EventRegistrar`：实体本地通道（原生事件）+ app 级通道（自定义事件），`HandlerId` 可注销 |
| `keyboard.rs` | 按键分类（`is_escape_key`、`is_enter_key`、`is_up_key`、`is_down_key`、`is_home_key`、`is_end_key`、`is_plain_text_key`、`is_activation_key`、`is_tab_key`、`is_delete_key`）与纯文本传播守卫（`guard_plain_text`） |
| `mouse.rs` | 鼠标守卫与标题栏拖窗：`stop_mouse_down`、`stop_click`、`prevent_default_down`、`start_window_move` |
| `select.rs` | 下拉选择的键盘语义：`select_key` 分类（`Confirm` / `Cancel` / `Move(SelectMove)`）与 `SelectMove::apply` 高亮移动（两端夹紧、不回绕） |
| `input.rs` | 面板接口 `TextFieldHost`：键盘管线（传播守卫 → 业务钩子 → 编辑尾巴）与 IME 提交尾巴。编辑引擎（`TextEdit`/`TextField`、编辑键与 IME 提交原语）与数字输入框（`NumberField` 组件本体——草稿文本/选区常驻实例与控件呈现、悬停状态均内部封装，宿主按字段常驻实例、渲染取 `snapshot()` 快照）均在根模块 `input.rs`，`TextField` 文本字段控件本体亦在根模块 `input.rs`，纯画家（`render_form_text`）在 `form.rs` |
| `ime.rs` | `ImeTextField` trait、IME 锚点层与 `impl_ime_text_input!` 宏（生成 GPUI `EntityInputHandler` 实现） |

根模块兼容重导出不变（`term_ui::ImeTextField`、`term_ui::impl_ime_text_input!` 等），新代码使用 `term_ui::event::*` 路径。

## 3. 分发语义

- `dispatch` / `dispatch_for` 按注册顺序调用同一类型 handler，**首个 `Handled` 即停止**；全部 `Ignored` 则整体返回 `Ignored`。
- 按事件类型精确匹配（`TypeId`）；`HandlerId` 单调递增、永不复用，`remove` / `remove_for` 按 id 注销。
- **分发期间禁止重入同一注册器**：handler 内不得再调用同一注册器的 `register` / `remove` / `dispatch`（内部借用未释放），也不得向同一注册器注册新 handler。需要联动时，改为发布另一个事件类型并由上层处理。

## 4. 原生事件：实体本地通道

GPUI 原生事件（键盘、鼠标等）注册到**接收实体自己的注册器**上，handler 直接拿到 `&mut` 实体与 `Context`，无需嵌套 `update`：

```rust
panel.events.register_for::<Self, gpui::KeyDownEvent, _>(
    |panel, event, window, cx| panel.dispatch_text_key(event, window, cx),
);
```

当注册器存放在目标实体自身时，不能一边借用注册器一边借用整个实体，应先把注册器取出来再分发。文本面板不手写这一模式：trait 提供方法 `on_text_key_down` 已封装（见 §5），view 只调用它。

## 5. 文本面板键盘管线（`TextFieldHost`）

文本字段是本仓库最常见的事件面，接入范式收敛为一个 trait。面板实现必填项，管线由 trait 提供，面板 `input.rs` 只剩字段映射与业务钩子。

### 5.1 必填方法

| 方法 | 含义 |
|---|---|
| `registrar_mut(&mut self) -> &mut EventRegistrar` | 本实体持有、发布键盘事件的注册器 |
| `active_text_field(&mut self) -> Option<TextField<'_>>` | 当前活动字段到通用编辑器的映射；无活动可编辑字段时返回 `None`（这也是单字段面板的聚焦门控） |
| `text_field_focused(&self) -> bool` | 是否有文本字段处于键盘焦点（驱动纯文本传播守卫） |
| `restart_caret(&mut self)` | 编辑后重启 caret 闪烁相位 |

可选覆盖：`multiline_text_editor(&self) -> bool`（默认 `false`；多行编辑器返回 `true`）、`business_text_key(...)`（默认返回 `None`）。

### 5.2 trait 提供的管线方法（不要在面板重复实现）

| 方法 | 用途 |
|---|---|
| `on_text_key_down(&mut self, event, window, cx)` | view 的 GPUI 接线点：取出注册器 → `dispatch_for` → 放回 |
| `dispatch_text_key(&mut self, event, window, cx) -> Outcome` | 注册到注册器的 handler 本体（管线顺序见 §5.3） |
| `commit_text_ime(&mut self, marked, range, replacement, mark, new_selection, cx, after)` | `ImeTextField::ime_replace` 的提交尾巴：提交成功后执行 `after` 回调、重启 caret、notify |

### 5.3 管线顺序（`dispatch_text_key`）

1. **传播守卫**：`guard_plain_text(text_field_focused(), ks, cx)`，防止平台文本输入兜底重复插入字符（命令快捷键不拦）；
2. **业务钩子**：`business_text_key` 返回 `Some(outcome)` 则直接以该 outcome 结束；
3. **通用编辑尾巴**：取 `active_text_field()`，不存在则返回 `Outcome::Ignored`；存在则应用按键（单行/多行），多行额外把 anchor/cursor 夹紧到文本长度，清 marked 范围，重启 caret，`stop_propagation` + `notify`，返回 `Outcome::Handled`。

### 5.4 业务钩子契约（`business_text_key`）

签名：`fn business_text_key(&mut self, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> Option<Outcome>`。

- 返回 `Some(Outcome::Handled)`：业务已消费（Escape/Enter 动作、模态吞键、快捷键），管线不再触碰编辑器；
- 返回 `None`：落入通用编辑尾巴（编辑器不存在时结果是 `Ignored`）；
- 钩子内的 `stop_propagation` / `notify` 按该业务分支的原有语义自理，不要假设管线会替业务分支补做，也不要重复做编辑尾巴已做的事。

按键判断使用 `keyboard.rs` 的分类函数，不要手写 `ks.key == "escape"` 等字面量比较。业务上确实不同的匹配（如只认 `enter` 不认 `return` 的 Ctrl+Enter）写在钩子里并加注释说明原因。

### 5.5 编辑器映射写法

每个字段在宿主结构体里常驻一个 `TextField<'static>` 实例，持有文本与选区（anchor/caret/IME marked）；面板不再持有共享的选区/IME 字段。`active_text_field` 返回该实例的借用引擎（`engine()`），渲染用 `snapshot()` / `snapshot_with_text(...)`。文本必须留在宿主存储的字段（持久化设置、`Zeroizing` 凭据、领域文档缓冲、隧道草稿等）只让实例持有选区/IME 状态，经 `engine_with_text(&mut text)` 驱动、`snapshot_with_text(text)` 渲染。

数字字段同理：宿主按字段常驻 `NumberField` 实例（草稿文本与选区归实例，字段文本/光标已私有化，经 `text()` / `set_cursor()` 等访问器读写），编辑会话开始时以绑定值文本 `set_text(...)` 重置实例，提交时读回 `text()` 写回绑定值，渲染用 `snapshot()`；未在编辑的字段以绑定值文本新建实例呈现。Workbench 的数字字段按 id 键存入实例表，Sender 按字段枚举键存入。terminal 查找栏的选区亦是常驻 `TextField` 实例（查询文本留在视图的领域字段，实例只持选区）。程序化聚焦（弹窗打开、Tab 切换）时由激活该字段的站点直接对实例 `move_to_end()` 并清 marked；只有字段以枚举变量表示或文本在外部存储时，才显式把字段传给 `reset_field_selection(field, cx)`——不得再按当前活动字段隐式派发复位。
值控件（下拉/滑杆/开关/复选/单选/分段）同理但不持有编辑会话：宿主按字段常驻 `term_ui::ValueHistory<旧值快照>`（克隆共享的内部栈，同 `TextViewport` 的常驻状态范式），控件仍是每帧构建器。变更处理器在改值前 `record_value_change(field, 旧值)`（类型化快照——枚举/字符串/布尔数值各归其位）并顺带把该字段标为活动值字段（触发打开的下拉在 `on_trigger_click` 用 `focus_value(field)` 只标活动、不记录）。`Ctrl+Z`（`event::is_undo_key`，Ctrl/Cmd+Z 非 Shift）只在无文本/数字字段活动时回滚活动值字段的最近旧值（`undo_active_value` 按字段分发写回），文本/数字字段活动时原有管线优先；无活动字段时不拦截（如发送给终端挂起）。滑杆拖拽在按下开始时记录一次，拖动过程不重复记录。值若存于对话框窗口自身状态（传输分段、Focus 草稿），对话框窗口在键处理入口拦截并经 `take_active_value_undo_with(current)` / `take_active_value_redo_with(current)` 取回旧值后本地应用。撤销/重做成对：宿主在切换前以 `current_value_undo` 快照字段现值压入对侧栈，`Ctrl+Shift+Z`（`event::is_redo_key`）对称回放；记录新变更清空重做栈。跳板 profile 多选切换是自逆操作（再切一次即回滚/重做），其现值快照以弹出的旧值自身代替。

文本字段的 Ctrl+Z/Ctrl+Shift+Z 与值控件分开、互不干扰：文本/数字活动时先走文本自身的历史（值控件回滚仅无文本活动时触发）。`TextField`/`NumberField` 实例内嵌克隆共享的历史栈（与 `TextViewport` 同范式，`engine()` 视图与常驻实例共享同一栈），`apply_key` 内置 chord 分发并在编辑前记录快照（文本+选区+marked，上限 100 步）：连续单字输入、连续退格/删除与一次 IME 组合（marked 更新+提交）各合并为一步（`edit_run_for_key` 分类，`EditRun`），粘贴/词删/移动等独立成步，无文本变化的编辑不记录，记录新变更清空重做栈；`set_text`/`clear`（会话开始、程序加载）清空历史。宿主自定义编辑路径同样落在这套机制上：Workbench 的 `edit_field_key` 经 `with_edit(run, …)` 记录、chord 经字段引擎转发后由既有写回发布，Workbench IME 经 `record_ime_edit(&current, marked)` 记录；终端查找栏因文本存域外字符串，键处理处以 `record_edit(&old_query, run)` 记录、`engine_with_text` 视图执行撤销/重做。数字字段的步进键（↑/↓）仍走宿主提交-改值-`set_text`，不入文本历史。


单字段（聚焦即门控）：

```rust
fn active_text_field(&mut self) -> Option<TextField<'_>> {
    if !self.search_focused {
        return None;
    }
    Some(self.state.query.engine())
}
```

多字段：按活动字段 match 到对应实例：

```rust
fn active_text_field(&mut self) -> Option<TextField<'_>> {
    match self.active_field {
        ActiveField::Filter => Some(self.state.filter.engine()),
        ActiveField::DialogName => Some(self.state.name_draft.engine()),
        ActiveField::None => None,
    }
}
```

多行编辑器额外覆盖 `multiline_text_editor` 返回 `true`；其 caret 若存放在业务状态里（如 sender 的 `state.cursor`），用 `engine_with_text_and_cursor(&mut buffer, &mut cursor)`（anchor/marked 归实例、caret 归文档状态）。

### 5.6 view 接线

view 只在 listener 里调用 trait 提供方法，不写转发逻辑：

```rust
.on_key_down(cx.listener(|panel, ev, window, cx| {
    term_ui::event::TextFieldHost::on_text_key_down(panel, ev, window, cx);
}))
```

（trait 已 import 时也可写 `panel.on_text_key_down(ev, window, cx)`。）

### 5.7 IME 接入

面板实现 `ImeTextField` 的必填成员（`ime_text`、`ime_selection`、`ime_marked_range`、`ime_unmark`、`ime_replace`）。marked 范围按活动字段从其 `TextField` 实例读取（组合天然按字段隔离，不再需要所有权门控字段），提交走 `ime_replace_ungated`：

```rust
fn ime_replace(&mut self, range, replacement, mark, new_selection, cx) {
    let marked = self.ime_marked_range();
    self.ime_replace_ungated(marked, range, replacement, mark, new_selection, cx);
}
```

文件末尾保留一行 `term_ui::impl_ime_text_input!(Panel);` 生成 `EntityInputHandler`。`ime_selection` 委托活动字段实例的 `selection_for(text)`；个别面板若需要门控变体（如 sender 的非编辑器状态报缓冲区末尾），保留自有实现并在注释里说明。面板公开的 `edit_selection(field, text)`（多字段面板带字段参数，委托实例的 `selection_for`）是 caret 渲染与跨 crate 测试使用的 API，保留 inherent 形式。

### 5.8 完整最小示例（单字段面板）

```rust
impl TextFieldHost for Panel {
    fn registrar_mut(&mut self) -> &mut term_ui::event::EventRegistrar {
        &mut self.events
    }

    fn active_text_field(&mut self) -> Option<TextField<'_>> {
        if !self.search_focused {
            return None;
        }
        Some(self.state.query.engine())
    }

    fn text_field_focused(&self) -> bool {
        self.search_focused
    }

    fn restart_caret(&mut self) {
        self.reset_caret();
    }

    fn business_text_key(&mut self, ks: &Keystroke, _window: &mut Window,
                         cx: &mut Context<Self>) -> Option<Outcome> {
        if !self.search_focused || !term_ui::event::is_escape_key(ks) {
            return None;
        }
        self.search_focused = false;
        self.state.search_open = false;
        self.state.query.clear();
        cx.notify();
        Some(Outcome::Handled)
    }
}
```

并在 `Panel::new` 中注册（见 §4），view 按 §5.6 接线。

## 6. 应用自定义事件：app 级通道

应用自身定义的事件（状态通知、主题变更、会话生命周期等）走 app 级注册：发射方持有注册器，处理方在工厂函数里一次性完成注册。

```rust
// 定义事件（事件类型本身就是契约）
pub(in crate::shell) struct StatusMessage(String);

// 处理方：注册唯一 handler
pub(in crate::shell) fn status_registrar(
    workbench: WeakEntity<Workbench>,
) -> term_ui::event::EventRegistrar {
    let registrar = term_ui::event::EventRegistrar::new();
    registrar.register::<StatusMessage, _>(move |event, _window, cx| {
        let Some(wb) = workbench.upgrade() else {
            return term_ui::event::Outcome::Ignored;
        };
        wb.update(cx, |wb, cx| {
            wb.status_message = event.0.clone();
            cx.notify();
        });
        term_ui::event::Outcome::Handled
    });
    registrar
}

// 发射方：在自己的注册器上发布（无窗口场景传 None）
self.status_events
    .dispatch(&panel_host::StatusMessage::new(message), None, cx);
```

要点：

- `window` 参数为 `Option`：无窗口上下文（如持有 `&mut App` 时）传 `None`；handler 不能假设窗口存在，不需要窗口就返回 `Ignored`；
- 需要多 handler、对象式处理时实现 `CustomEventHandler<E>` 并用 `register_handler` 注册；临时处理用闭包即可；
- 注册器归**接收方作用域**持有（如一个工作台窗口一份），发射方通过工厂拿到同一注册器的句柄发布——不要把裸函数直调藏在发射方里。

## 7. select、toggle 与其他非文本控件

`mouse.rs` 的四个守卫/拖窗函数作为 GPUI listener 闭包使用（如 `.on_mouse_down(gpui::MouseButton::Left, term_ui::event::stop_mouse_down)`），不经注册器分发。面板专属的点击、拖拽处理留在各自 view 中，属于业务决策。滚动条与下拉选择控件在根模块 `scrollbar.rs`、`select.rs`（几何、绘制与拖拽状态，不是事件管线）。只有当同一事件需要多个独立处理者按序接力时，才走注册器实体本地通道（§4）。

下拉选择（select）已封装为 `select.rs` 的 `Select` 组件：触发器与内嵌 anchored 弹窗（整屏拟合、滚动视口）由组件提供，打开状态、选项集合与高亮索引归调用方所有（`.open(bool)` / `.options(vec![SelectOption::new(value, label)...])` / `.on_trigger_click(...)` / `.on_select(...)`，选中值经 `.selected_value(v)` 标记；可编辑组合框用 `.editable(true)`，此时触发器点击回调只挂尾部箭头）。菜单面与选项行同一文件内收拢为 `SelectMenu`（普通/定位两形态 + `.scroll_rows(...)` 滚动视口 + `.on_scroll(...)` + `.slide_animation(...)` 入场动画）与 `SelectPopup`（deferred anchored 落点，`Select` 内部即用此组件）、`select_option` 行零件；由主窗口 popover 托管、自行定位的面板菜单（monitor / sender 间隔与目标模式、工作台原生弹层菜单）用 `SelectMenu` / `SelectPopup` + `select_option` 装配，不再手拼菜单面。滑块已封装为 `slider.rs` 的 `Slider` 组件（`.fraction(f)` / `.label(...)` / `.bounds_sink(cell)` 发布实测轨道 bounds 供外部拖拽接线、`.on_mouse_down(...)` 转发按下；只读展示用 `Slider::readonly`），指针位置到值的映射统一走 `slider_fraction_from_position`，业务值域（不透明度 30–100 等）仍归调用方。弹窗布局已封装为 `dialog.rs` 的组件族，组装入口首选 `Dialog` 组件（`Dialog::{new,embedded,native,titled}` + `.padded()`（非滚动体）/`.scroll(id)`（滚动视口，含 `.track_scroll` / `.on_scroll` / `.scrollbar(el)`）+ `.footer(el)` + `.bordered(bool)`，以及根 `.id()` / `.track_focus()` / `.key_context()` / `.on_mouse_down|move|up|up_out()` / `.on_key_down()` / `.capture_any_mouse_down()` / `.capture_key_down()` builder），业务对话框与原生对话框窗口根一律用它拼装（标题栏变体由 `titled(..., native_chrome)` 按装饰模式选择；固定头+滚动列表类复合 body 用裸 `Dialog::new` 挂 `DialogContent` 子布局）。零件（`DialogTitlebar::{new,embedded}` / `DialogBody` / `DialogContent` / `DialogScrollContent` / `DialogFooter` / `DialogPaddedContent` / `DialogBorder` / `InfoRow`）仍保留供 Dialog 内部与子布局拼装，`dialog_surface` 供自建根元素的宿主使用。键盘语义统一走 `select_key` 分类，不要在每个 select 上重写一遍 `match ks.key`：

```rust
match term_ui::event::select_key(ks) {
    Some(term_ui::event::SelectKey::Cancel) => { /* 关闭弹层 */ }
    Some(term_ui::event::SelectKey::Move(m)) => {
        self.highlight = m.apply(self.highlight, OPTIONS.len());
    }
    Some(term_ui::event::SelectKey::Confirm) => { /* 取 OPTIONS[self.highlight] */ }
    None => {}
}
```

`Confirm` 认 Enter/Return/Space，`Cancel` 认 Escape，`Move` 认上/下键（含方向键变体）、Home、End；`SelectMove::apply` 两端夹紧不回绕，空列表返回 0。树形展开等非线性列表（如文件夹选择器）不使用本分类，其左/右键展开语义是业务逻辑。

toggle 类控件已全部组件化：`switch` 在 `switch.rs`，`Checkbox` 在 `checkbox.rs`，`Radio` / `SegmentedGroup` / `SegmentedOption` 在 `form.rs`，点击切换由调用方在 `.on_click` 里完成（翻转状态并 notify）。菜单、表格、面板筛选与滚动条、状态徽标/仪表同样已组件化（`menu.rs` 的 `MenuPanel`/`MenuRow`/`IconMenuRow`/`MenuScrollContent`/`MenuSeparator`/`DragPreview`、`table.rs` 的 `TableCell`/`TableHeaderCell`/`TableHeader`/`TableRow`/`TableResizer`、`panel.rs` 的 `PanelFilterBar`/`PanelFilterInput`/`PanelFilterIndicator`、`scrollbar.rs` 的 `PanelScrollbar`、`status.rs` 的 `Meter`/`StatusShortcutBadge`），业务模块（explorer/filer/monitor/sender/tunnel/session）一律用这些组件装配，不再调用旧 `create_*` 工厂；monitor 间隔与 sender 目标的触发器面仍由 app popover 层托管定位，触发器壳与菜单面复用 `select_trigger_shell` / `SelectMenu` 零件。控件封装一律采用结构体 + `new` + `RenderOnce` 范式（见 `rules/STYLED.md`「组件建设与验证」），不要新增委托式组件或 `create_*` 元素工厂。需要键盘激活时，激活键的判定统一用 `keyboard.rs` 的 `is_activation_key`（Enter/Return/Space），与 select 的 `Confirm` 同源；不要自创空格/回车组合。带焦点的原生按钮由 GPUI 自身处理 Tab/Enter/Space 激活（见 `button.rs`），不在本范式内另行实现。

## 8. 新接入清单

新增一个带文本字段的面板时：

1. Panel 结构体增加 `events: term_ui::event::EventRegistrar` 字段，`new()` 时构造并注册键盘 handler（§4）；
2. 在 `input.rs` 实现 `TextFieldHost` 必填项（§5.1、§5.5），业务键写入 `business_text_key`（§5.4）；
3. 实现 `ImeTextField`，`ime_replace` 走 `commit_text_ime`（§5.7），文件末尾 `impl_ime_text_input!(Panel);`；
4. view 的 listener 改调 `on_text_key_down`（§5.6）；
5. 保留公开 `edit_selection` 一行委托（§5.7）；
6. 若需要跨组件通知，定义自定义事件类型并按 §6 接线，不要新增直调函数；
7. 验证：`cargo check --workspace --all-targets`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（见 `BUILD_AND_TEST.md`）。

## 9. 明确禁止

- 在业务 crate 里手写编辑键应用、IME 提交拼装、传播守卫、登记尾巴（apply key 后清 marked / 重启 caret / stop / notify 的组合）——这些已由 `TextFieldHost` 与 `TextField` 提供；
- 在 `event/` 内引用任何面板字段、业务枚举或 Host 回调；
- 组件之间直接调用对方的事件处理方法代替发布事件；
- 在 handler 内向同一注册器注册、注销或重入分发（§3）；
- 把业务决策（Escape 做什么、校验规则、字段激活）下沉进 `event/`。
- 新增委托式控件组件（持有预建 `Stateful<Div>` 并转发 `Styled`/`ParentElement`/`InteractiveElement`）或返回 `Div` 的 `create_*` 元素工厂——控件封装一律用结构体 + `new` + `RenderOnce` 范式（见 `rules/STYLED.md`）；

## 10. 现存例外（尚未迁移）

以下部分只使用了通用零件（键盘分类、编辑键、IME 提交），路由仍为 inherent 直调，不在本范式覆盖内；新增代码不得效仿，迁移按同一模式后续进行：

- `term-app` 壳层：`Workbench::handle_text_input_key` 及其 `edit_field_key` / `edit_selection` / `handle_number_key`（编辑尾已统一至 `term_ui::NumberField::apply_key`，与 sender 共用；含密码掩码与 `Zeroizing` 语义）、`MetroDialogWindow::handle_key_down`（其 select 弹层已改用通用 `select_key`/`SelectMove` 分类与移动，整体路由仍为 inherent 直调）；
- `term-ui` 现存 `create_*` 元素工厂仅剩两处（`tab.rs` 的 `create_tab_bar` / `create_tab_item`、`icon.rs` 的 `create_icon`）：前者因调用方需在 Stateful 表面直接链式挂载 gpui 泛型 drag/drop 处理器（`drag_over` / `on_drag` / `on_drop`），组件无法无类型擦除地转发（见 `tab.rs` 模块文档）；后者是返回叶子 `Svg` 的图标构造器而非 Div 工厂。其余原工厂已全部迁移为结构体组件（`form.rs` 的 `Fieldset` / `FormSection` / `FormLabel` / `FormHint` / `FormPreview` / `ScrollingTextHitbox`、`tab.rs` 的 `TabTitle` / `TabCloseButton`、`event/ime.rs` 的 `ImeAnchor`，以及 `button.rs`、`switch.rs`、`input.rs` 的 `NumberField`、`select.rs` 组件族、`slider.rs` 的 `Slider`、`dialog.rs` 组件族、`checkbox.rs` 的 `Checkbox`、`form.rs` 的 `Radio`/`SegmentedGroup`/`SegmentedOption`、`menu.rs` 组件族、`table.rs` 组件族、`panel.rs` 组件族、`scrollbar.rs` 的 `PanelScrollbar`、`status.rs` 的 `Meter`/`StatusShortcutBadge`）；`input.rs` 的数字步进壳层已收为模块私有零件，不再公开。按 `rules/STYLED.md` 控件范式，迁移完成前不得新增同类工厂。纯几何 / 阴影函数（高度计算、`BoxShadow`、scrollbar 几何、`status_workspace_width_limit`）与 `select.rs` 中保留的呈现小零件（`select_trigger_shell`、`select_option`、`select_value`、`select_indicator`，无状态拼装零件，不是控件工厂）不在本范式范围；
- `term-terminal` 的 `TerminalView::on_key_down` 与 `render/input.rs`：终端 VT 按键编码，非文本字段事件；
- `term-vt` 的 alacritty 事件/输入层；
- 各 crate 的 GPUI actions（`actions.rs`）：GPUI 自身机制，不经注册器。
