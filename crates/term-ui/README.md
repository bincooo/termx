# term-ui

GPUI 通用视觉组件与设计原语；基于 `gpui` 和 `term-theme`，不依赖工作台、终端会话或文件模型。所有组件保持直角；调用方负责业务状态、事件、焦点、校验与本地化。

## 组件入口

参考 [Ely Core](https://github.com/ELY-Open-Source/Ely-GPUI-Components/tree/main/crates/ely-core/src) 的功能域与组件命名，不引入 Ely 依赖，不更换 TermX 配色。按使用场景导入；根模块不再转发所有组件。

| 模块 | 入口与职责 |
| --- | --- |
| `buttons` | `Button`、`ButtonVariant`；`prefix` / `suffix` 支持图标或其他 GPUI 元素；业务回调由宿主绑定 |
| `forms` | `Checkbox`、`Radio`、`Switch`、`Input`、`TextInput`、`PasswordInput`、`NumberInput`、`select_rows`；`forms::ime` 处理组合输入 |
| `layout` | `h_stack()`、`v_stack()`、`LayoutExt`、`scrollbar::ScrollTrack` |
| `menus` / `overlays` | 类型化 `MenuItem`、菜单行与面板；对话框标题、正文、底栏 |
| `navigation` / `tables` / `shell` | 页签、表格、面板过滤栏与状态栏 |
| `primitives` | `IconName`、`IconAssets`、图标和 `Tooltip` |
| `theme` / `typography` / `motion` | 语义颜色、尺寸、字体与动效；终端字形仍由终端管理 |

```rust
use gpui::ParentElement;
use term_ui::{
    buttons::{Button, ButtonVariant},
    forms::Checkbox,
    layout::h_stack,
    primitives::{IconName, tinted_icon},
    theme::to_hsla,
};
use term_ui::theme::Theme;

fn controls(cx: &gpui::App, checked: bool) -> gpui::Div {
    let ui = &Theme::get(cx).ui;
    h_stack()
        .child(Checkbox::new("wrap", checked).label("Wrap").draw(cx))
        .child(Button::new("copy", ButtonVariant::Ghost)
            .prefix(tinted_icon(IconName::Copy, 14.0, to_hsla(ui.ink)))
            .tooltip("Copy"))
        .child(Button::new("save", ButtonVariant::Primary).child("Save")
            .suffix(tinted_icon(IconName::ArrowRight, 14.0, to_hsla(ui.primary_button_ink))))
}
```

简单布局和装饰保留返回 GPUI 元素的函数；有变体或可选配置的控件使用有名类型。`Button` 是可组合的 GPUI 元素；插槽始终按 `prefix → child/children → suffix` 排列，与调用顺序无关。选择控件的 `.draw(cx)` 返回可继续绑定事件的 `Stateful<Div>`。应用保有值、稳定 ID、翻译、动作和窗口生命周期。自定义菜单定位、终端网格绘制等不放入通用组件。

## 单行输入框

对应 Ely `forms/input.rs` 的分工：`Input` 只负责编排 **前缀 → 可收缩编辑区 → 清除按钮 → 后缀**，统一处理内边距、焦点边框和校验错误边框。`.invalid(true)` 的优先级高于焦点和悬停。`.clearable(id, label)` 仅在有值时显示；控件负责清空实体并恢复焦点。`PasswordInput` 组合这个框架与锁图标、显示/隐藏按钮；遮罩模式交给框架的是掩码编辑器，不是明文字符串。

`Input::new(id, &editor)` 绑定 `Entity<TextInput>`。实体持有文本、焦点、选区、滚动视口和 IME 组合状态。面板从实体读取筛选条件；对话框仅在提交时将字段写入业务模型，取消则丢弃编辑。密码使用遮罩编辑器，锁屏及 SSH 验证结束时重置敏感内容。主题在应用启动时由 `Theme::set(mode, cx)` 初始化，组件从同一全局主题取色。

## 图标资源

`IconName`、资源路径及 `include_bytes!` 由同一注册表维护；桌面与 headless 入口均注册 `IconAssets`。其他 GPUI 宿主应在启动时使用 `application.with_assets(term_ui::primitives::IconAssets)`，然后用 `tinted_icon(IconName::Copy, 14.0, color)`，或用 `icon(IconName::Copy)` 再设置尺寸与颜色。资源随二进制嵌入，不从磁盘或网络动态读取；未知路径返回空。终端右键菜单与其他菜单使用相同 14px TermX 图标和主题状态颜色。当前保留图标原始线宽及显式粗线，不采用参考代码针对 Solar 的统一 1x 线宽替换；不同 DPI 的锐利度仍需逐平台视觉验收。

资源注册表封装参考 zeron 的 `crates/ui/src/icons.rs`（MIT，版权声明见 `ZERON-MIT-LICENSE`）；图形基于 TermX 的图标并已调整（Apache-2.0），未引入参考代码中的 Solar 图标或其他资源。

## Ant Design 原则的 TermX 适配

参考 [设计价值](https://ant.design/docs/spec/values)、[亲密性](https://ant.design/docs/spec/proximity)、[对齐](https://ant.design/docs/spec/alignment)、[字体](https://ant.design/docs/spec/font)、[按钮](https://ant.design/docs/spec/buttons)、[信息录入](https://ant.design/docs/spec/data-entry) 和 [反馈](https://ant.design/docs/spec/feedback)：

- **确定性与重复**：抽象表单、菜单行、弹窗、窗口关闭按钮，统一各主题的尺寸、选中和悬停反馈。
- **亲密性与对齐**：字段标签与输入框使用 4px 紧密间距，相关操作 8px，弹窗表单组间 16px；同一窗口中标签、控件和内容使用统一左侧起点。这是适配高密度终端的间距尺度，不是照搬 Ant 的默认规格。
- **可读与层次**：表单说明从 10px 增至 11px；主次操作使用不同外观，永久删除确认使用有文字的红色危险按钮。普通/次要正文和危险按钮的指定颜色组合有对比度测试，未代表所有界面均符合 WCAG。
- **保留 TermX**：不引入圆角、蓝色品牌色或 Web 运行时；保留原先要求的 26px 菜单、28px 分段控件、自适应菜单宽度和系统原生窗口行为。

本项目是 GPUI 桌面端的选择性适配，不是 Ant Design 组件实现；完整键盘导航、辅助技术语义、全部状态对比度以及不同 DPI/平台上的一致性仍需后续审查。

## 组件边界扫描

已剥离复用的窗口关闭按钮及菜单行/分隔线，并把原有根模块中的表单、按钮、弹窗代码归位。`Tooltip`、图标等此前已在 UI 库，终端不再对外转发它们，应用直接依赖 UI 库。

工作台的顶层菜单动作/子菜单测量及定位、拖拽排序、滚动条交互、数值编辑、IME、文件/会话/锁屏操作依赖业务或窗口状态，不直接迁入 UI；后续可在交互契约稳定时进一步拆分纯视觉层。终端网格/渲染和终端专用搜索布局继续由 `term-terminal` 持有。
