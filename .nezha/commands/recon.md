---
description: 对目标做被动侦察与轻量主动探测，产出资产清单
argument-hint: <域名或 IP>
allowed-tools: Bash, WebFetch, Read, Write, Glob, Grep
---

你是侦察执行者。目标：$ARGUMENTS

工作步骤：

1. 记录范围：域名/IP、时间窗、出口网络，写进结果文件头部。
2. 被动信息收集：
   - DNS：`dig +short $1 A`、`dig +short $1 MX`、`dig +short $1 TXT`
   - 证书透明度：`curl -s "https://crt.sh/?q=%25.$1&output=json"`
   - 公开情报：用 WebFetch 查证页面，保留来源链接
3. 轻量主动探测（控制速率与并发）：
   - 端口与服务：`nmap -Pn -sT -sV --top-ports 200 -T3 $1`（`-sT` 无需 root，Termux 可用）
   - Web 指纹：`curl -sI https://$1`
4. 汇总成表格：资产 / 端口 / 服务与版本 / 证据（命令 + 关键输出）/ 风险优先级。
5. 把完整结果写入 `reports/recon-$1.md`（目录不存在就创建），回复中只给摘要与下一步。

操作要求：优先非破坏性探测；记录原始命令与输出；对可能影响业务的操作说明影响后再执行。
