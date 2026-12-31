# TermX 工程开发规则

本文档汇总当前仓库的工程约定，并单独保留当前终端任务的会话约束。它不是执行构建或测试的授权。

## 优先级与冲突处理

1. 用户最新的明确指令优先于仓库 README、Makefile、CI 和历史实现。
2. 当前会话的资源与验证限制见 [terminal.md](terminal.md)，优先于其中列出的 Cargo 命令。
3. 仓库配置优先于个人习惯；发现旧文档与最新用户指令冲突时，应记录冲突并按最新指令处理。
4. 例如，`crates/term-ui/README.md` 中关于终端渲染归属的旧描述，应服从“所有视图放在 `crates/term-app`”的最新要求。

## 通用工程规则

### 1. Workspace 与 crate 边界

- 项目是 Rust workspace，使用 Rust 2024 edition，最低版本为 Rust 1.96；工具链为 stable。
- 新增 crate 必须显式加入根 `Cargo.toml` 的 `members`，并按需加入 `workspace.dependencies` 和消费 crate 的 path dependency。
- 内部 crate 使用 `path` 依赖，避免重复声明相同依赖；外部依赖优先复用根 `workspace.dependencies`。
- Manifest、`Cargo.lock` 和实际依赖关系必须保持一致，但不得因锁文件更新而引入无关的全量依赖升级。
- 当前主要验证平台是 Linux/X11；不要把其他平台的“理论实现”误写成已完成的跨平台验收。

### 2. Rust 代码质量

- 工作区默认禁止 `unsafe_code`，并禁止 `unsafe_op_in_unsafe_fn`；只有 crate 明确声明并解释例外时才允许存在存量豁免，新代码不应随意复制豁免。
- Clippy 默认禁止生产代码中的 `unwrap`/`expect`，禁止 `dbg!`；`todo!` 保留为警告。测试代码可按 `clippy.toml` 使用断言辅助宏。
- 不引入调试输出、未完成的占位实现或没有说明原因的 lint 例外。
- 保留现有 crate 的存量豁免不代表新模块可以继续扩大例外范围。

### 3. 格式与文件规范

- 文件使用 UTF-8、LF、结尾换行和去除尾部空格。
- Rust 使用 4 空格缩进；TOML、YAML、Markdown、JSON 使用 2 空格缩进。
- 仓库 CI 通常要求 formatting、Clippy 和测试通过；这些门禁不代表当前会话可以执行编译。
- 在无法执行格式化工具时，应手动保持风格，并使用只读 `git diff --check` 检查 whitespace，同时明确说明未格式化或未编译验证。

### 4. 依赖与 vendor

- 不执行全量 `cargo generate-lockfile` 或无关依赖升级；锁文件变化应尽量最小。
- `vendor/` 中的依赖副本只通过根 `Cargo.toml` 的 `[patch.crates-io]` 使用，实际修改须同步更新 `vendor/patches/` 及升级说明。
- 不直接修改 vendor 副本而留下无法追踪的补丁；升级依赖时重新检查补丁兼容性。

### 5. UI 与业务逻辑边界

- `term-ui` 只负责通用视觉组件和设计原语，不承担工作台、终端会话、文件模型等业务状态。
- 所有新的业务视图，包括终端视图，都应放在 `crates/term-app`；核心 crate 只负责模型、解析、传输、会话等逻辑，不提供 GPUI 视图或视图 re-export。
- 应用层负责业务状态、事件、焦点、校验、本地化和窗口生命周期；通用组件不替代这些职责。
- 视觉风格保持 TermX 直角设计及 Dark、Light、Gold 主题，不引入圆角、Web 运行时或其他品牌风格。

### 6. 安全与隐私

- 连接配置可能包含主机名、用户名和私钥路径，分享前必须检查；不要把凭据写入规则、日志或外部链接。
- 核心连接 Profile 应保持不保存密码的边界，认证由具体传输层处理。
- 终端输出和导出内容可能包含敏感信息，不直接在不可信环境中重放或分享。

## 验证规则

- 仓库 CI 配置了 formatting、Clippy、workspace tests、cargo-deny 和 Windows check 等门禁。
- 这些命令仅用于了解仓库 CI 要求，不授权执行；当前及后续对话仍须遵守 [terminal.md](terminal.md) 中的禁编译约束，除非用户明确撤销。
- 只读源码审查、API 对照和 `git diff --check` 可以用于静态检查，但不能代替编译或运行验证；完成后必须如实标注验证状态。

## 规则索引

- [当前终端任务规则](terminal.md)：资源限制、分支基线、统一终端架构和检查清单。
