//! 带 YAML frontmatter 的 Markdown 文件解析。
//!
//! Claude Code 的 `.claude/agents/*.md`、`.claude/commands/*.md` 都使用
//! `---` 包裹的 YAML 头 + Markdown 正文。本模块提供统一的解析。

use serde_yaml::Value;

/// 解析结果：frontmatter 数据 + 正文。
#[derive(Debug, Clone, PartialEq)]
pub struct Frontmatter {
    pub data: Value,
    pub body: String,
}

impl Frontmatter {
    /// 没有 frontmatter 时的空数据。
    pub fn empty(body: impl Into<String>) -> Self {
        Self {
            data: Value::Null,
            body: body.into(),
        }
    }

    pub fn string(&self, key: &str) -> Option<String> {
        let value = self.data.get(key)?;
        match value {
            Value::String(text) => {
                let text = text.trim();
                if text.is_empty() {
                    None
                } else {
                    Some(text.to_string())
                }
            }
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    }

    /// 读取字符串列表，支持 YAML 数组或 `"a, b"` 形式。
    pub fn list(&self, key: &str) -> Option<Vec<String>> {
        let value = self.data.get(key)?;
        match value {
            Value::Sequence(items) => Some(
                items
                    .iter()
                    .filter_map(|item| match item {
                        Value::String(text) => Some(text.trim().to_string()),
                        _ => None,
                    })
                    .filter(|item| !item.is_empty())
                    .collect(),
            ),
            Value::String(text) => {
                let list: Vec<String> = text
                    .split(',')
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect();
                if list.is_empty() {
                    None
                } else {
                    Some(list)
                }
            }
            _ => None,
        }
    }
}

/// 解析 Markdown：若以 `---` 开头则读取 YAML 头，否则整篇都是正文。
pub fn parse(text: &str) -> Result<Frontmatter, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = text.replace("\r\n", "\n");
    let mut lines = normalized.lines();

    let first = match lines.next() {
        Some(line) => line.trim(),
        None => return Ok(Frontmatter::empty(String::new())),
    };
    if first != "---" {
        return Ok(Frontmatter::empty(normalized));
    }

    let mut yaml_lines: Vec<&str> = Vec::new();
    let mut closed = false;
    let mut consumed = 1;
    for line in lines.by_ref() {
        consumed += 1;
        if line.trim() == "---" {
            closed = true;
            break;
        }
        yaml_lines.push(line);
    }
    if !closed {
        return Err("frontmatter 缺少结束的 ---".into());
    }

    let yaml = yaml_lines.join("\n");
    let data = if yaml.trim().is_empty() {
        Value::Null
    } else {
        serde_yaml::from_str::<Value>(&yaml)
            .map_err(|error| format!("frontmatter YAML 无效：{error}"))?
    };
    let body = normalized
        .lines()
        .skip(consumed)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_start_matches('\n')
        .to_string();
    Ok(Frontmatter { data, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_frontmatter() {
        let text =
            "---\nname: test\ndescription: something\ntools: [Read, Grep]\n---\n\n正文内容\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.string("name").as_deref(), Some("test"));
        assert_eq!(
            parsed.list("tools"),
            Some(vec!["Read".to_string(), "Grep".to_string()])
        );
        assert_eq!(parsed.body.trim(), "正文内容");
    }

    #[test]
    fn without_frontmatter_body_is_whole_text() {
        let parsed = parse("# 标题\n正文\n").unwrap();
        assert_eq!(parsed.data, Value::Null);
        assert_eq!(parsed.body, "# 标题\n正文\n");
    }

    #[test]
    fn crlf_is_normalised() {
        let parsed = parse("---\r\nname: x\r\n---\r\nbody\r\n").unwrap();
        assert_eq!(parsed.string("name").as_deref(), Some("x"));
        assert_eq!(parsed.body.trim(), "body");
    }

    #[test]
    fn unterminated_frontmatter_is_error() {
        assert!(parse("---\nname: x\nbody").is_err());
    }

    #[test]
    fn empty_sequence_is_some_empty() {
        let parsed = parse("---\ntools: []\n---\n").unwrap();
        assert_eq!(parsed.list("tools"), Some(Vec::new()));
    }

    #[test]
    fn list_from_comma_string() {
        let parsed = parse("---\ntools: Read, Grep, Bash\n---\n").unwrap();
        assert_eq!(
            parsed.list("tools"),
            Some(vec![
                "Read".to_string(),
                "Grep".to_string(),
                "Bash".to_string()
            ])
        );
    }

    #[test]
    fn invalid_yaml_is_error() {
        assert!(parse("---\nname: [unclosed\n---\n").is_err());
    }

    #[test]
    fn empty_string_field_is_none() {
        let parsed = parse("---\nname: ''\n---\n").unwrap();
        assert_eq!(parsed.string("name"), None);
    }

    #[test]
    fn bom_is_stripped() {
        let parsed = parse("\u{feff}---\nname: x\n---\n").unwrap();
        assert_eq!(parsed.string("name").as_deref(), Some("x"));
    }

    #[test]
    fn empty_frontmatter_is_allowed() {
        let parsed = parse("---\n---\nbody").unwrap();
        assert_eq!(parsed.data, Value::Null);
        assert_eq!(parsed.body, "body");
    }
}
