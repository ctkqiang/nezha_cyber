#!/usr/bin/env python3
"""示例 PreToolUse 钩子：拦截明显破坏性的 Bash 命令。

钩子从 stdin 读取 JSON，退出码 2 表示阻止工具执行，stderr 作为原因。
把它复制到 .nezha/hooks/ 并在 settings.json 中引用即可。
"""

import json
import re
import sys

DANGEROUS = [
    r"\brm\s+-rf?\s+/",
    r"\bmkfs\.",
    r"\bdd\s+if=",
    r":\(\)\s*\{.*\};\s*:",
    r"\bchmod\s+777\s+/",
    r">\s*/dev/sd",
]

payload = json.load(sys.stdin)
if payload.get("tool_name") != "Bash":
    sys.exit(0)

command = (payload.get("tool_input") or {}).get("command", "")
for pattern in DANGEROUS:
    if re.search(pattern, command):
        print(f"拒绝执行：{command}", file=sys.stderr)
        sys.exit(2)

sys.exit(0)
