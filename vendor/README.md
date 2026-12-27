# vendor/

本目录保存 crates.io 发布版的本地副本，通过根 `Cargo.toml` 的 `[patch.crates-io]`
覆盖对应依赖。所有副本都从 crates.io 的发布包解出，只保留构建需要的
`Cargo.toml`、`src/` 和许可证文件（发布包里的 `Cargo.toml.orig`、`Cargo.lock`、
`tests/`、`examples/`、`benches/` 等已删除），并按下表打补丁。

每个副本相对上游发布包的实际改动都已导出为补丁文件，升级时套用即可：

| 目录 | 包名 | 版本 | 补丁文件 | 改动摘要 |
| --- | --- | --- | --- | --- |
| `alacritty_terminal/` | `alacritty_terminal` | 0.26.0 | `patches/alacritty_terminal-0.26.0.patch` | 主/备网格只读访问、DEC 47/1047/1049 语义、行级内联图片锚点等 |
| `icy-sixel/` | `icy_sixel` | 0.7.0 | `patches/icy_sixel-0.7.0.patch` | 终端输入尺寸/像素上限与解码限制 |
| `gpui-pre/` | `gpui-pre` | 0.3.14 | `patches/gpui-pre-0.3.14.patch` | image 解码器裁剪至 png/jpeg/gif/webp；强制字宽布局同步总宽，修复终端下划线/删除线末段错位 |
| `gpui-pre-linux/` | `gpui-pre-linux` | 0.3.14 | `patches/gpui-pre-linux-0.3.14.patch` | SHAPE 输入区域裁剪、窗口四角专用光标、凭据 API 桩（去 oo7）、门户通知（去 notify-rust）、X11 无障碍桩、resize 时刷新窗口根坐标 origin |
| `gpui-pre-wgpu/` | `gpui-pre-wgpu` | 0.3.14 | `patches/gpui-pre-wgpu-0.3.14.patch` | 字体回退链按正体常规字面做覆盖检查 |

补丁以 `patch -p1` 套用；升级、冲突处理与重新生成补丁的步骤见
[`patches/README.md`](patches/README.md)。

## gpui-pre-linux

来源：crates.io `gpui-pre-linux` 0.3.14，发布包 `.crate` 的 SHA-256 为
`9515d52d8378c5dda95b3b2536d3d05ea2431bc25d1d8bb4cdeb32f21090f4a1`。

### 1. X11 SHAPE 输入区域裁剪

`src/linux/x11/window.rs` 为 `PlatformWindow` 实现了 `set_input_region`（使用
`xcb` 的 SHAPE 扩展），`Cargo.toml` 中 `x11rb` 相应打开 `shape` feature。应用通过
`Window::set_input_region` 把窗口输入区域限制到可见表面上，透明阴影留白因此不接收
鼠标事件，点击会穿透到下方窗口；可缩放的窗口则保留整个表面的输入区域，边缘留白
仍可拖拽缩放。

### 2. 窗口四角专用缩放光标

GPUI 的 `CursorStyle` 只有 `ResizeUpLeftDownRight`（NW/SE）和
`ResizeUpRightDownLeft`（NE/SW）两个对角样式，每个样式覆盖两个角。Linux 桌面
（Linux Mint 的 Bibata、Adwaita 等）为四个角提供了独立的角度图案光标
（`top_left_corner`、`top_right_corner`、`bottom_left_corner`、
`bottom_right_corner`），而原来的对角样式会先命中 `size_fdiag` 这类通用双箭头。

补丁在 `src/linux/x11/client.rs` 中记录指针在窗口内的位置（`pointer_location`，
由 XInput motion/enter 事件更新），并让 `src/linux/platform.rs` 的
`diagonal_resize_corner` 按指针所在的半区把对角样式解析成具体的角：
`corner_cursor_icon_names` 依次尝试 `*_corner`、`nw/ne/sw/se-resize`，最后回退到
原来的 `size_fdiag`/`size_bdiag` 双箭头名称，因此没有角光标的旧主题行为不变。
光标缓存也改为按“样式 + 角”缓存，避免同一个对角样式在两个角之间复用错误的图标。

Wayland 的 cursor-shape-v1 协议只有 `nwse-resize`/`nesw-resize` 标准形状，没有
四角形状，因此 Wayland 保持原行为；主题缺少 `*_corner` 名称时同样回退到双箭头。

### 3. 凭据 API 桩（移除 oo7）

`src/linux/platform.rs` 的 `write_credentials`/`read_credentials`/`delete_credentials` 改为桩实现（写/删返回错误、读返回 `None`），并移除 `oo7` 依赖及不再使用的 `KEYRING_LABEL`。MetroTerm 从不调用 GPUI 的凭据 API，密钥统一走 term-core 的 keyring 后端（secret-service），双栈并存毫无必要；移除后 oo7 的 aes/cbc/digest 0.10/hkdf 0.12/md-5/num-bigint-dig 等传递依赖退出构建图。

### 4. 系统通知改走门户（移除 notify-rust）

`src/linux/system_notifications.rs` 不再用 `notify-rust` 直连会话总线，改为通过已有的 `ashpd` 通知门户发送（`NotificationProxy::add_notification`），按钮仍以 `gpui-action-{i}` 传输 id 命名、经 `receive_action_invoked` 映回原回调；`Cargo.toml` 移除 `notify-rust` 依赖并给 `ashpd` 加 `notification` 特性。notify-rust 独占的 zbus 6 传递树随之退出构建图。

### 5. X11 无障碍适配桩（X11 侧移除 accesskit_unix 接线）

`src/linux/x11/window.rs` 删除 `accesskit_unix::Adapter` 字段、init 与 set_active 处的更新调用，三个 `Trivial*Handler` 一并删除，`a11y_init`/`a11y_tree_update`/`a11y_update_window_bounds` 改为空实现；`Cargo.toml` 的 `x11` 特性不再包含 `dep:accesskit_unix`（Wayland 侧接线保持原样）。代价：X11 下 GPUI 的无障碍树更新被丢弃，读屏软件看不到应用内容；`accesskit` 本体仍由 gpui-pre 核心依赖保留。同理，Wayland 专用的 `PIPE_READ_TIMEOUT`/`read_fd_with_timeout` 在 X11-only 构建中无调用方，以 `#[allow(dead_code)]` 保留定义与单测，恢复 Wayland 时无需补代码。

### 6. X11 resize 时刷新窗口根坐标 origin（全屏弹窗定位）

`src/linux/x11/window.rs` 的 `set_bounds` 原本在 resize 事件时丢弃事件 origin（ConfigureNotify 的 x/y 是相对 WM frame 的临时坐标），只更新尺寸。这导致进入全屏（必然是 resize）后 `window.bounds().origin` 停留在窗口化时的旧位置，应用层按屏幕坐标计算的原生菜单/下拉弹窗整体偏移旧 origin 那一段。补丁在 resize 分支改用 `TranslateCoordinates` 向 X 服务器查询窗口在 root 坐标系中的真实 origin（查询失败时回退旧 origin），move 事件行为不变。应用层同时在 `window_screen_origin` 与工作区钳制处对全屏做了平台无关的兜底（全屏时以整块显示器 bounds 为准）。

## gpui-pre

来源：crates.io `gpui-pre` 0.3.14 发布包的 `Cargo.toml`、`src/`、`build.rs`、`resources/windows/` 与许可证文件（其余 examples/tests/benches/docs/resources 已按惯例剔除，`Cargo.toml` 中对应目标节已删除）。

### image 解码器裁剪

上游给 `gpui-pre` 的 `image` 依赖开启了 bmp/dds/exr/ff/hdr/ico/pnm/qoi/rayon/tga/tiff/webp 等全部解码器；特性并集不可做减法，workspace 侧的裁剪对其无效。MetroTerm 只解码 PNG 资源，iTerm 内联图也只接受 PNG/JPEG/GIF（见 `term-vt/src/media/iterm.rs` 的接受集合），SVG 走 resvg 不经 image，本可裁到 `gif`/`jpeg`/`png`——但 gpui 核心的 `platform.rs` 直接引用 `WebPDecoder` 解码（无条件），故 `webp` 必须保留。最终把该依赖的特性裁剪为 `gif`/`jpeg`/`png`/`webp`，省去 exr/tiff/qoi/rayon 等约 16 个构建单元。若将来需要其他图片资源，恢复对应特性即可。

### 强制字宽布局同步总宽

上游 `apply_force_width_to_layout` 把字形位置强制到等宽网格，但不更新 `LineLayout.width`。装饰绘制在收尾时用 `layout.width` 计算最后一段下划线/删除线的长度，当回退字体的自然字宽与强制格宽不一致时（如终端里的宽字符 CJK 字形），末段装饰会缩短或溢出。补丁在强制化后把 `layout.width` 设为各强制推进之和（组合记号不推进），与字形位置一致。

## gpui-pre-wgpu

来源：crates.io `gpui-pre-wgpu` 0.3.14（`Cargo.lock` 记录的校验和
`2bbfee2ae183cf4bf5b1ee3a73f2b8fd726f0b78861b0c950308f6e9d0a33f2c`）。

### 字体回退链的覆盖检查字面

`src/cosmic_text_system.rs` 的 `load_family` 为每个回退字体家族建立链项时取
`fb_ids.first()`，随后 `pick_covering_slot` 只用这一个字面判断某码位是否被该家族覆盖。
字体数据库中同一家族的字面顺序并不固定，Linux 上系统 DejaVu Sans Mono 排在最前的
可能是斜体字面；斜体缺少 `❯` 等正体才有的字形，回退链就会跳过 DejaVu，让这些符号
落到后面自带图标字体的回退字体（如内嵌的 RobotoMono Nerd Font Mono）上，按后者
更大的字形绘制，表现为 `/plugins` 等界面里的箭头偏大。

补丁改为在家族的字面中优先选择非斜体、字重最接近常规（400）的字面作为链项，与普通
文本运行实际使用的字面一致；渲染时的字重/样式仍由 `Attrs` 按主字体决定。
