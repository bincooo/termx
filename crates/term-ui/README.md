# term-ui

GPUI 通用视觉组件与设计原语；只依赖 `gpui` 和 `term-theme`，不依赖工作台、终端会话或文件模型。所有组件保持直角；通用事件 plumbing 位于 `event/` 目录，调用方负责业务状态、业务决策（字段映射、Escape/Enter 动作）、校验与本地化。

## 设计变量

`design.rs` 公开 `MetroDesignTokens`、`MetroDesignColors` 和 `MetroDesignMetrics`：调用 `for_mode` 解析主题，或从调用方已有 `UiTokens` 构造以保留覆盖。语义颜色映射 `term-theme` 的唯一调色板，不维护第二套色值；表单、下拉、按钮、弹窗、状态徽标和紧凑阴影已有接入。使用方式、完整三主题表、尺寸和更新命令见 [`rules/STYLED.md`](../../rules/STYLED.md)。其余工作台定制色仍可通过细粒度 `UiTokens` 使用，尚未全部迁移。

## 模块

- `design.rs`：跨主题语义颜色和组件几何变量，依托 `term-theme` 的色值源。

- `button.rs`：图标按钮、主要/次要操作、弹窗按钮、危险操作和窗口关闭按钮。
- `checkbox.rs`：方形复选框组件（可选标签；点击切换由调用方在 `.on_click(...)` 中完成）。
- `dialog.rs`：弹窗布局组件族。首选组装入口是 `Dialog`（`Dialog::new/embedded/native/titled`，`.padded()` / `.scroll(id)`（含 `.track_scroll` / `.on_scroll` / `.scrollbar`）两种 body 模式、`.footer(...)`、`.bordered(...)`、根 id/焦点/键上下文与鼠标键盘处理器 builder），其余零件（`DialogTitlebar` / `DialogBody` / `DialogContent` / `DialogScrollContent` / `DialogFooter` / `DialogPaddedContent` / `DialogBorder` / `InfoRow`）仍可单独拼装，根元素自建时可用泛型样式辅助 `dialog_surface`；原生或自绘边框由调用方决定。
- `form.rs`：控件无关的字段外框 `FormField`（标签/提示/错误/必填/禁用/只读/横排布局，任意输入控件经 `.child(...)` 传入）、标签、提示、`Radio` / `SegmentedGroup` / `SegmentedOption` 组件、数字步进器、光标和文本命中。
- `select.rs`：下拉选择的 `Select` / `SelectMenu` / `SelectPopup` 组件、`SelectOption` 与呈现/几何辅助。
- `slider.rs`：滑块的 `Slider` 组件与位置映射（业务拖拽接线归宿主窗口）。
- `menu.rs`：菜单组件族（`MenuPanel`（含 `positioned` / `native` 形态）、`MenuRow`、`IconMenuRow`、`MenuScrollContent`、`MenuSeparator`、`DragPreview`）与纯几何/阴影函数（`create_menu_panel_height*`、`create_floating_menu_shadows` 等）；弹层定位、禁用逻辑、快捷键和菜单动作由调用方负责。
- `table.rs`：表格组件族（`TableHeader` / `TableHeaderCell` / `TableRow` / `TableCell` / `TableResizer`）与 `MetroTableColumn` 列规格。
- `panel.rs`：停靠面板筛选行组件（`PanelFilterBar` / `PanelFilterInput` / `PanelFilterIndicator`）。
- `scrollbar.rs`：滚动条几何与 `PanelScrollbar` 组件（点击轨道跳转、溢出状态回调宿主视图）。
- `status.rs`：状态指示（`Meter`、`StatusShortcutBadge`）与纯几何 `status_workspace_width_limit`。
- `motion.rs`：参考 [gpui-motion](https://github.com/tecwds/gpui-motion) 设计的通用动画原语，适配本项目 vendored `gpui-pre`（不依赖 `gpui-component`）。`loop_motion` 用 `Animation::repeat_synced` 把循环相位锁到应用共享时钟，`light_sweep_bar` 提供自带裁剪的流光条（金色主题标签顶边使用），并遵循 GPUI 内置的 `reduce_motion` 静态帧回退。`light_sweep_bar` 将光带栅格化为一次性的 SVG 精灵并用场景级 `TimedTransformation` 平移，后续帧只呈现已有场景、不重绘视图；光带从裁剪区左侧外起步，SVG 额外带一段透明尾部，既保证从左侧平滑滑入，也避免初始位姿完全在裁剪区外而被 GPUI 剔除（被剔除的精灵不会注册动画）。`shimmer_text` 提供文字流光（会话面板里工作中的 Agent 名称使用）：按字素着色，只改颜色不改布局，高亮带每 2 秒自左向右扫过一次、限 30fps，`reduce_motion` 下停在不带高亮的首帧。`loop_motion` 循环会每帧重绘整个窗口，`shimmer_text` 同样在挂载期间持续重绘视图，不要在空闲界面常驻挂载。元素 ID 必须稳定且在同级唯一。
- `tooltip.rs`：延迟提示、元数据提示及清理。
- `icon.rs`：嵌入的 Metro SVG 图标注册表、GPUI AssetSource 和渲染入口；资源位于 `assets/icons/`。
- `event/`：通用事件 plumbing 目录（见下）。

弹窗按钮与表单文字由原生 GPUI 实现；按钮提供焦点、键盘激活与无障碍角色，具体动作由调用方负责。Linux 下可运行 `bash scripts/tests/test-native-controls-gui.sh` 验证键盘及首选项鼠标操作（需 Xvfb、openbox、xdotool）。

根模块重新导出组件以便调用；接口文档见各组件的 Rust 注释。分段控件支持两个及以上等宽选项，28px 高，黑白主题采用中性灰，金色主题保留强调色；菜单行 26px。输入框和弹窗按钮保持紧凑规格。可复用的 `TextViewport` 在输入内容超宽时跟随光标横向滚动，并在裁剪区域内提供 UTF-8 字形命中；工作台拥有编辑状态，密码视图只传入掩码。`input.rs` 提供 Unicode 字素及词边界导航，以及各输入框共用的键盘编辑（`TextEdit`）和输入法编辑逻辑（UTF-16 换算、`commit_ime_edit`）；面板视图实现 `ImeTextField` 后用 `impl_ime_text_input!` 接入平台输入法。`PanelScrollbar` 是面板列表共用的点击跳转滚动条（构造时传入滚动句柄、拇指色与宿主视图的弱实体引用）。下拉选择已封装为 `select.rs` 的 `Select` 组件：触发器与内嵌 anchored 弹窗（整屏高度拟合、溢出滚动条）由组件提供，构造时经 `&UiTokens` 解析主题色；调用方用 `.open(bool)` 持有开关状态、`.options(vec![SelectOption::new(value, label)…])` 提供选项（`.detail()` 副文本、`.trailing()` 尾部标记、`.highlighted(bool)` 高亮行）、`.on_trigger_click(...)` 翻转开关、`.on_select(...)` 接收选中值并自行关闭；`.selected_value(v)` / `.selected_opt(v)` 标记当前值；`.editable(true)` 为可编辑组合框（点击回调只挂尾部箭头，子元素为文本编辑区）；`.custom_rows(rows, count)` 供文件夹树等复合行；`.height_limit(px)` / `.popup_width(px)` 限制弹窗高度/宽度（异宽时右缘与触发器对齐）；`.bounds_sink(cell)` 将实测触发器边框同步给调用方持有的 Cell（对话框根部外点关闭用）；`.scroll_state(state)` 复用调用方持有的滚动状态（文件夹树/主题列表）。弹窗在触发器所在窗口内定位，不再开原生子窗口；触发器与选项不附加 tooltip。popover 托管、自行定位的面板菜单用同模块的 `SelectMenu`（普通/`positioned` 两形态，`.scroll_rows(...)` 内置滚动视口、`.on_scroll(...)` 吞滚轮、`.slide_animation(...)` 入场淡入上滑）与 `SelectPopup`（deferred anchored 落点组件）装配，选项行用 `select_option`，触发器与几何继续用 `select_trigger_shell` / `select_value` / `select_indicator` / `select_menu_height_at_scale` / `select_popup_rect_fit` 等辅助。菜单滚动视口内容溢出时预留 10px 轨道并支持滚轮、点击轨道和拖动，不溢出时不显示轨道，调用者根据实际可用高度判定溢出并保持 `SelectScrollState` 跨帧复用。滑块封装为 `slider.rs` 的 `Slider` 组件（`.fraction(0.0..=1.0)` 定位、`.label(...)` 右端读数、`.bounds_sink(cell)` 发布实测轨道 bounds 供外部拖拽、`.on_mouse_down(...)` 转发按下，只读展示用 `Slider::readonly`）；`slider_fraction_from_position` 把指针 x 映射为 fraction（5px thumb inset），业务值域仍由调用方换算。

## 图标资源

`IconName`、资源路径及 `include_bytes!` 由同一注册表维护；桌面与 headless 入口均注册 `IconAssets`。其他 GPUI 宿主应在启动时使用 `application.with_assets(term_ui::IconAssets)`，然后用 `create_icon(IconName::Copy, 14.0, color)`，或用 `icon(IconName::Copy)` 再设置尺寸与颜色。资源随二进制嵌入，不从磁盘或网络动态读取；未知路径返回空。终端右键菜单与其他菜单使用相同 14px Metro 图标和主题状态颜色。当前保留图标原始线宽及显式粗线，不采用参考代码针对 Solar 的统一 1x 线宽替换；不同 DPI 的锐利度仍需逐平台视觉验收。

资源注册表封装参考 zeron 的 `crates/ui/src/icons.rs`（MIT，版权声明见 `ZERON-MIT-LICENSE`）；图形基于 MetroTerm 的图标并已调整（Apache-2.0），未引入参考代码中的 Solar 图标或其他资源。

## Ant Design 原则的 Metro 适配

参考 [设计价值](https://ant.design/docs/spec/values)、[亲密性](https://ant.design/docs/spec/proximity)、[对齐](https://ant.design/docs/spec/alignment)、[字体](https://ant.design/docs/spec/font)、[按钮](https://ant.design/docs/spec/buttons)、[信息录入](https://ant.design/docs/spec/data-entry) 和 [反馈](https://ant.design/docs/spec/feedback)：

- **确定性与重复**：抽象表单、菜单行、弹窗、窗口关闭按钮，统一各主题的尺寸、选中和悬停反馈。
- **亲密性与对齐**：字段标签与输入框使用 4px 紧密间距，相关操作 8px，弹窗表单组间 16px；同一窗口中标签、控件和内容使用统一左侧起点。这是适配高密度终端的间距尺度，不是照搬 Ant 的默认规格。
- **可读与层次**：表单说明从 10px 增至 11px；主次操作使用不同外观，永久删除确认使用有文字的红色危险按钮。普通/次要正文和危险按钮的指定颜色组合有对比度测试，未代表所有界面均符合 WCAG。
- **保留 Metro**：不引入圆角、蓝色品牌色或 Web 运行时；保留原先要求的 26px 菜单、28px 分段控件、自适应菜单宽度和系统原生窗口行为。

本项目是 GPUI 桌面端的选择性适配，不是 Ant Design 组件实现；完整键盘导航、辅助技术语义、全部状态对比度以及不同 DPI/平台上的一致性仍需后续审查。

## 组件边界扫描

已剥离复用的窗口关闭按钮及菜单行/分隔线，并把原有根模块中的表单、按钮、弹窗代码归位。`MetroTooltip`、图标等此前已在 UI 库，终端不再对外转发它们，应用直接依赖 UI 库。

工作台的顶层菜单动作/子菜单测量及定位、拖拽排序、文件/会话/锁屏操作依赖业务或窗口状态，不直接迁入 UI；终端网格/渲染和终端专用搜索布局继续由 `term-terminal` 持有。

`event/` 目录是通用事件代码的唯一归处：`keyboard.rs` 统一 Escape/Enter/上下键分类与纯文本键的传播守卫（`guard_plain_text`），`mouse.rs` 提供吞事件、防默认与窗口拖动的 `on_mouse_down`/`on_click` 处理器，`input.rs` 提供文本面板的通用键盘管线（`TextFieldHost`）与 IME 提交尾巴，编辑引擎（`TextEdit`/`TextField`）与 Unicode 编辑原语在根模块 `input.rs`，`select.rs` 提供下拉选择的通用键盘处理（`select_key` 分类与 `SelectMove` 夹紧移动），`ime.rs` 是平台 IME 桥，滚动条与下拉滚动视口控件在根模块 `scrollbar.rs`/`select.rs`（`Select` / `SelectMenu` / `SelectPopup` 组件及其滚动视口）。根模块路径保持兼容（`term_ui::ImeTextField`、`term_ui::PanelScrollbar`、`term_ui::impl_ime_text_input!` 等不变）。全部事件都经 `registrar.rs` 的 `EventRegistrar` 注册与分发：原生事件（如键盘）走实体本地的 `register_for`/`dispatch_for`（handler 直接收到 `&mut` 实体与 `Context`，各面板在 `new()` 时把自身键盘 handler 注册到自身注册器），应用自定义事件走 app 级的 `register`/`dispatch`（`CustomEventHandler` 对象或闭包均可，`HandlerId` 可注销）；`core.rs` 只保留与控件无关的 `Outcome`；文本侧由常驻的 `TextField` 实例（自管文本、选区偏移与 marked 范围；宿主存储的文本经借用引擎驱动；自带 Ctrl+Z/Ctrl+Shift+Z 文本撤销/重做历史，连续输入/退格/IME 组合各合并一步）提供编辑键与 IME 提交引擎，数字侧由常驻的 `NumberField` 实例（自管草稿文本与选区；会话开始时以绑定值文本 `set_text`、提交时读回 `text()`、渲染取 `snapshot()`）提供数字编辑与步进呈现；值控件侧由按字段常驻的 `ValueHistory<T>`（宿主持有、克隆共享的旧值栈）支持 Ctrl+Z 撤销 / Ctrl+Shift+Z 重做（变更前记录旧值，撤销/重做时宿主快照现值压入对侧栈、焦点字段的最近一步由宿主分发写回，见 `rules/EVENT_USAGE.md` §5.5），`TextFieldHost` trait 提供共享键盘管线（传播守卫、业务钩子、编辑尾巴、IME 提交尾巴）与注册器接线点。各面板实现该接口（自身注册器、活动字段到编辑器的映射、聚焦谓词、caret 重启），在业务钩子中路由业务键、返回 `Outcome`，并在 `new()` 时把管线入口注册到自身注册器；面板 `input.rs` 只保留字段映射与业务决策：活动字段、Escape/Enter 的具体动作、校验与 Host 回调。
