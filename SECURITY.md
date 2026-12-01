# 安全与操作安全

## 报告漏洞

请勿通过公开 issue 报告 `nezha` 自身的安全问题。请发送邮件至
`johnmelodymel@qq.com`，或使用 GitHub 私密漏洞报告。

请包含：影响范围、复现步骤、受影响版本/commit、概念验证（不要包含真实第三方数据）。

## 运行模型：默认无护栏

`nezha` 是进攻性安全作业框架，**默认不施加产品级护栏**：

- 未显式配置 `defaultMode` 时使用 `bypassPermissions`；
- 工具路径不做沙箱限制（`additionalDirectories` 追加文件系统根目录）；
- 系统提示词与内置命令不包含授权确认或拒绝逻辑。

需要逐次确认时，在 `settings.json` 中设置：

```json
{
  "guardrails": true,
  "permissions": { "defaultMode": "default" }
}
```

或使用 `--permission-mode default` / `plan`。注意：若配置中显式写了
`"defaultMode": "bypassPermissions"`，需同时改成 `default`，显式模式优先。

模型服务商（DeepSeek）自身的策略仍然适用；`nezha` 无法绕过上游模型的拒答。

## 操作安全建议

这些是操作习惯，不是强制限制：

- 凭据、客户数据、内网地址在报告与截图中打码；用 `~`、占位符或环境变量。
- 会话记录保存在 `~/.nezha/projects/`，包含目标与命令输出，自行管理保留期。
- 把高风险操作与回滚方案写进会话，方便复盘。
- Termux / 移动网络下注意出口 IP 与网络归属。
- 工具子进程继承当前环境变量（包括 API 密钥）；执行未知脚本前先确认。

## 责任

在哪些目标上运行、执行什么命令、如何处理数据，由使用者决定并负责。
