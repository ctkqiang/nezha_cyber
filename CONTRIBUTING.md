# 贡献指南

感谢参与哪吒网络安全（`nezha`）的开发。提交代码前请确认以下事项。

## 环境

```bash
rustup toolchain install stable
rustup component add rustfmt clippy rust-src
cargo build
cargo test
```

`rust-toolchain.toml` 已声明 `rustfmt` / `clippy` / `rust-src`，正常执行
`cargo` 时会自动补齐。`rust-src` 只用于 rust-analyzer 的源码跳转。

## 常见构建错误

如果在 `cargo build` 过程中看到：

```text
info: downloading component rust-src
info: rolling back changes
error: component download failed ... No such file or directory
error: could not compile `proc-macro2` (build script)
```

这是编辑器（rust-analyzer / VS Code）在你编译的同时调用
`rustup component add`，组件下载失败后 rustup 回滚了工具链，正好把正在使用的
`rustc` 换掉，导致构建脚本编译失败。

处理：

```bash
rustup component add rustfmt clippy rust-src   # 先安装完组件
cargo build                                     # 再构建
```

不要在 `cargo build` / `cargo test` 运行时并行安装或更新工具链组件。

## 提交前检查

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

四项必须全部通过，且不要引入新的 warning。

## 代码约定

- 注释、文档、面向用户的文案使用中文；标识符、工具名、JSON 字段使用英文。
- 新增工具：实现 `src/tools::Tool`，在 `ToolRegistry::builtin()` 注册，补单元测试，
  并在 `NEZHA.md` / README 的工具表中登记。
- 新增斜杠命令：内置命令加在 `commands::builtin()` 并在 `ui::app::run_command` 分发；
  别名加在 `commands::ALIASES`，隐藏扩展设 `hidden: true`（菜单不显示、完整输入可执行）；
  项目命令写成 `.nezha/commands/*.md`。
- 修改引擎（`src/query/`）后必须跑 `cargo test --test engine_test`，
  它用本地 mock HTTP 服务验证完整的工具循环与权限分支。
- 新增依赖前先说明理由；优先标准库与已有依赖。

## 提交信息

使用 Conventional Commits：

```text
feat(tools): 增加 WebFetch 工具
fix(ui): 修复中文输入光标错位
docs: 更新权限规则说明
```

## 操作安全

- 示例、测试与文档中不要出现真实目标、真实凭据或客户数据；统一用占位符。
- 工具子进程继承环境变量，测试里不要依赖真实 API 密钥。
- 发现 `nezha` 自身的安全问题请走私密渠道，见 [SECURITY.md](SECURITY.md)。

## 目录速览

```text
src/cli.rs        参数解析
src/query/        智能体循环
src/tools/        工具实现
src/permissions/  权限规则
src/commands/     斜杠命令
src/agents/       子智能体
src/session/      JSONL 会话记录
src/ui/           TUI
```
