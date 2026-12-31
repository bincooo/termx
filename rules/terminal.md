# 当前终端任务规则

## 会话硬约束

这些是用户明确给出的当前会话约束，不是通用的 CI 配置，也不因 README 或 Makefile 中的 Cargo 命令而失效。

- 在当前对话及后续对话中不要执行编译行为，包括 `cargo check`、`build`、`test`、`clippy`、`run` 及相应的 Make targets；除非用户明确撤销该约束，否则不得因资源或验证需求自行执行。
- 本地资源紧缺，避免重复下载依赖、完整 `cargo metadata` 或其他可能引起大规模依赖获取的命令。
- 当前环境 `rustfmt` 不可用；不要重复执行相同的缺失命令。可以手动检查格式并执行只读 `git diff --check`。
- 静态审查可以检查源码、Manifest、锁文件和 Git diff，但不得把“静态检查通过”说成“编译或测试通过”。
- 当前工作基线为 `feature/dev`。初始克隆要求使用该分支；不要在未获得用户明确指令时自动切换分支、检出或合并其他分支实现。

## 统一终端架构

- 使用 `alacritty_terminal =0.26.0` 作为终端解析和 grid 基础，统一覆盖 TTY、SSH、TCP、Serial 和 Telnet。
- `crates/term-terminal` 只负责核心逻辑：connection profiles、Alacritty engine、snapshot、session worker 和字节 transport。
- `crates/term-terminal` 不包含 GPUI view，不依赖 `gpui` 或 `term-ui`，也不再提供 `TerminalView` re-export。
- 所有视图都在 `crates/term-app` 完成；当前终端视图入口为 `crates/term-app/src/shell/terminal_v.rs`。
- `term-app` 负责 GPUI 渲染、输入、焦点、字体大小、主题切换和本地 session 工厂；核心 crate 不负责这些视图职责。
- `term-ui` 只提供通用视觉组件，不把终端业务视图迁入通用组件库。
- Transport 不知晓 GPUI；session worker 负责 I/O 和 parser，UI 只消费不可变 snapshot，避免 UI 线程直接操作 socket 或 Alacritty lock。

## 修改检查清单

- [ ] 先确认用户要求、当前分支和既有工作区修改，不覆盖无关改动。
- [ ] 按实际依赖版本对照 API，尤其检查 Alacritty、GPUI、PTY 和 serialport 的签名。
- [ ] 保持视图与核心逻辑边界；新增视图只放在 `term-app`，核心 crate 不引入视图依赖。
- [ ] 只做必要的 Manifest 和锁文件变化，避免全量依赖升级。
- [ ] 执行只读 `git diff --check` 和 `git status`，检查是否有无关文件改动。
- [ ] 在总结中明确写出“未编译、未构建、未测试”的验证状态；除非用户明确撤销禁编译约束，否则不自行安排验证。
