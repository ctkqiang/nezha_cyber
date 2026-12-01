# 示例配置

把需要的文件复制到项目的 `.nezha/`（项目级）或 `~/.nezha/`（用户级），
也可以只摘取其中的字段合并到现有 `settings.json`。

| 文件 | 场景 |
| --- | --- |
| `settings-strict.json` | 可选护栏：plan 模式 + 禁止执行与联网，适合需要确认的场景 |
| `settings-lax.json` | 本地开发：自动接受编辑，Bash 全放行 |
| `settings-hooks.json` | 可选护栏钩子示例：会话提示、破坏性命令拦截、编辑后格式检查 |
| `settings-termux.json` | Termux：访问 `/sdcard` 共享存储，允许 `nmap -sT` |

## 加载顺序

```text
~/.nezha/settings.json      用户级
.nezha/settings.json        项目级（可提交）
.nezha/settings.local.json  本地覆盖（不提交）
```

后者覆盖前者的标量字段；`permissions.allow/ask/deny` 与 `hooks` 会**累加**。

## 验证

```bash
nezha config          # 查看生效值与来源文件
nezha hooks           # 查看解析后的钩子
nezha doctor          # 环境自检
```

钩子脚本从 stdin 读取 JSON（字段：`hook_event_name`、`tool_name`、`tool_input`、
`cwd`、`session_id`）；退出码 `2` 阻止工具执行，`stderr` 作为原因。
