---
description: 对指定路径做代码安全审计，输出可复现证据
argument-hint: [路径，默认当前仓库]
allowed-tools: Read, Grep, Glob, LS, Bash, Write
---

对 `$ARGUMENTS`（为空时审计当前仓库）做一次安全审计，只报告**已确认**的问题。

流程：

1. 摸清入口：路由、控制器、反序列化点、文件上传、模板渲染、命令拼接、鉴权中间件。
2. 用 Grep 搜索危险模式（按语言调整）：
   - 命令执行：`Command::new`、`exec(`、`system(`、`popen`、`child_process`
   - 注入：字符串拼接的 SQL、`format!`/`f-string` 进查询、`eval`、`innerHTML`
   - 密钥：`api_key`、`secret`、`token`、`password`、`BEGIN PRIVATE KEY`
   - 反序列化：`pickle.loads`、`ObjectInputStream`、`yaml.load`
3. 对每个候选点走数据流：外部输入 → 过滤/转义 → 危险汇聚点，判断是否真的可利用。
4. 给出证据：`路径:行号`、请求样例、预期结果与实际结果、影响说明。
5. 给出可落地的修复（具体 diff），并按严重程度排序。

输出格式：结论 → 证据（按严重度）→ 修复建议 → 未确认但值得关注的线索。

要求：把推测标成"待验证"；动态测试前说明影响与回滚。
