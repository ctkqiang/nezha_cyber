//! 会话与 transcript —— 对齐 Claude Code 的 JSONL 会话记录。
//!
//! 每个会话保存为 `~/.nezha/projects/<slug>/<session-id>.jsonl`，
//! 每行一条记录，追加写入，进程崩溃也不会丢历史：
//!
//! ```text
//! {"type":"meta","session":{...}}
//! {"type":"message","timestamp":"...","message":{...}}
//! {"type":"usage","usage":{...}}
//! {"type":"summary","summary":"..."}
//! ```
//!
//! `/resume` 会列出当前项目最近的会话。

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::api::types::{ApiMessage, Message, Role, Usage};
use crate::config::paths::ConfigPaths;
use crate::tools::ToolDisplay;

/// 会话会话（内存中的完整状态）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub cwd: PathBuf,
    pub model: String,
    pub agent: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `/compact` 生成的上下文摘要（会注入系统提示词）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// 工具结果的展示附加信息（diff 等），按 tool_call_id 索引。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tool_meta: BTreeMap<String, ToolDisplay>,
    #[serde(default)]
    pub usage: Usage,
}

impl Session {
    /// 新建会话。
    pub fn new(
        cwd: impl Into<PathBuf>,
        model: impl Into<String>,
        agent: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            cwd: cwd.into(),
            model: model.into(),
            agent: agent.into(),
            created_at: now,
            updated_at: now,
            title: None,
            summary: None,
            messages: Vec::new(),
            tool_meta: BTreeMap::new(),
            usage: Usage::default(),
        }
    }

    /// 追加一条消息并更新时间。
    pub fn push(&mut self, message: Message) {
        self.updated_at = Utc::now();
        if self.title.is_none() && message.role == Role::User {
            self.title = Some(truncate_title(&message.content));
        }
        self.messages.push(message);
    }

    /// 追加一条用户消息。
    pub fn push_user(&mut self, content: impl Into<String>) {
        self.push(Message::user(content));
    }

    /// 会话标题（无标题时回退到 id 前 8 位）。
    pub fn display_title(&self) -> String {
        self.title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("会话 {}", self.id.chars().take(8).collect::<String>()))
    }

    /// 第一条用户输入，用于列表预览。
    pub fn preview(&self) -> String {
        self.messages
            .iter()
            .find(|message| message.role == Role::User)
            .map(|message| crate::text::truncate_width(message.content.trim(), 80))
            .unwrap_or_else(|| "(空会话)".to_string())
    }

    /// 最后一条助手文本。
    pub fn last_assistant_text(&self) -> Option<&str> {
        self.messages
            .iter()
            .rev()
            .find(|message| message.role == Role::Assistant && !message.content.trim().is_empty())
            .map(|message| message.content.as_str())
    }

    /// 消息条数。
    pub fn message_count(&self) -> usize {
        self.messages.len()
    }

    /// 转为 API 消息（排除本地 System 提示）。
    ///
    /// `Message::name` 在本地用于展示原始命令 / 原始输入，不发送给模型。
    pub fn api_messages(&self) -> Vec<ApiMessage> {
        self.messages
            .iter()
            .filter(|message| message.role != Role::System)
            .map(|message| {
                let mut api = ApiMessage::from(message);
                api.name = None;
                api
            })
            .collect()
    }

    /// 更新用量。
    pub fn add_usage(&mut self, usage: Usage) {
        self.usage.prompt_tokens += usage.prompt_tokens;
        self.usage.completion_tokens += usage.completion_tokens;
        self.usage.total_tokens += usage.total_tokens;
    }

    /// 应用压缩结果：保留摘要，清空消息，避免上下文继续膨胀。
    pub fn apply_compaction(&mut self, summary: String) {
        self.summary = Some(summary);
        self.messages.clear();
        self.updated_at = Utc::now();
    }
}

fn truncate_title(text: &str) -> String {
    let first_line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("会话");
    crate::text::truncate_width(first_line, 45)
}

/// 会话列表中的一行。
#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: String,
    pub path: PathBuf,
    pub modified: DateTime<Local>,
    pub updated: DateTime<Local>,
    pub messages: usize,
    pub title: String,
    pub preview: String,
    pub model: String,
    pub agent: String,
    pub total_tokens: u64,
}

/// transcript 读写。
#[derive(Debug, Clone)]
pub struct TranscriptStore {
    dir: PathBuf,
}

impl TranscriptStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// 使用当前项目对应的目录。
    pub fn for_paths(paths: &ConfigPaths) -> Self {
        Self::new(paths.transcript_dir())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for(&self, session_id: &str) -> PathBuf {
        self.dir.join(format!("{session_id}.jsonl"))
    }

    /// 创建 transcript 文件并写入 meta 行。
    pub fn create(&self, session: &Session) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|error| format!("创建会话目录失败：{error}"))?;
        let path = self.path_for(&session.id);
        let meta = serde_json::json!({
            "type": "meta",
            "session": {
                "id": session.id,
                "cwd": session.cwd,
                "model": session.model,
                "agent": session.agent,
                "createdAt": session.created_at,
                "title": session.title,
            }
        });
        let mut file =
            std::fs::File::create(&path).map_err(|error| format!("创建会话文件失败：{error}"))?;
        writeln!(file, "{meta}").map_err(|error| format!("写入会话失败：{error}"))?;
        Ok(path)
    }

    /// 追加一条消息。
    pub fn append_message(
        &self,
        session: &Session,
        message: &Message,
        display: Option<&ToolDisplay>,
    ) -> Result<(), String> {
        let path = self.path_for(&session.id);
        if !path.exists() {
            self.create(session)?;
        }
        let mut record = serde_json::json!({
            "type": "message",
            "timestamp": Utc::now(),
            "message": message,
        });
        if let Some(display) = display {
            record["display"] = serde_json::to_value(display).unwrap_or(serde_json::Value::Null);
        }
        self.append_line(&path, &record.to_string())
    }

    /// 追加一条摘要。
    pub fn append_summary(&self, session: &Session, summary: &str) -> Result<(), String> {
        let path = self.path_for(&session.id);
        let record = serde_json::json!({
            "type": "summary",
            "timestamp": Utc::now(),
            "summary": summary,
        });
        self.append_line(&path, &record.to_string())
    }

    fn append_line(&self, path: &Path, line: &str) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| format!("打开会话文件失败：{error}"))?;
        writeln!(file, "{line}").map_err(|error| format!("写入会话失败：{error}"))
    }

    /// 重写整个文件（用于落盘最终状态）。
    pub fn save(&self, session: &Session) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|error| format!("创建会话目录失败：{error}"))?;
        let path = self.path_for(&session.id);
        let mut lines = Vec::new();
        lines.push(
            serde_json::json!({
                "type": "meta",
                "session": {
                    "id": session.id,
                    "cwd": session.cwd,
                    "model": session.model,
                    "agent": session.agent,
                    "createdAt": session.created_at,
                    "title": session.title,
                }
            })
            .to_string(),
        );
        if let Some(summary) = &session.summary {
            lines.push(serde_json::json!({"type": "summary", "summary": summary}).to_string());
        }
        for message in &session.messages {
            let mut record = serde_json::json!({
                "type": "message",
                "timestamp": session.updated_at,
                "message": message,
            });
            if let Some(display) = message
                .tool_call_id
                .as_ref()
                .and_then(|id| session.tool_meta.get(id))
            {
                record["display"] =
                    serde_json::to_value(display).unwrap_or(serde_json::Value::Null);
            }
            lines.push(record.to_string());
        }
        lines.push(serde_json::json!({"type": "usage", "usage": session.usage}).to_string());
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(&path, text).map_err(|error| format!("写入会话失败：{error}"))?;
        Ok(path)
    }

    /// 读取一个 transcript。
    pub fn load(&self, path: &Path) -> Result<Session, String> {
        let text =
            std::fs::read_to_string(path).map_err(|error| format!("读取会话失败：{error}"))?;
        parse_transcript(&text, path)
    }

    /// 按会话 ID 读取。
    pub fn load_id(&self, session_id: &str) -> Result<Session, String> {
        let path = self.path_for(session_id);
        self.load(&path)
    }

    /// 列出最近的会话（按更新时间倒序）。
    pub fn list(&self, limit: usize) -> Vec<SessionSummary> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut summaries: Vec<SessionSummary> = entries
            .flatten()
            .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("jsonl"))
            .filter_map(|entry| summary_of(&entry.path()))
            .collect();
        summaries.sort_by_key(|summary| std::cmp::Reverse(summary.updated));
        summaries.truncate(limit);
        summaries
    }

    /// 最近一次会话。
    pub fn latest(&self) -> Option<SessionSummary> {
        self.list(1).into_iter().next()
    }
}

fn parse_transcript(text: &str, path: &Path) -> Result<Session, String> {
    let fallback_id = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "session".into());
    let now = Utc::now();
    let mut session = Session {
        id: fallback_id,
        cwd: PathBuf::new(),
        model: String::new(),
        agent: String::new(),
        created_at: now,
        updated_at: now,
        title: None,
        summary: None,
        messages: Vec::new(),
        tool_meta: BTreeMap::new(),
        usage: Usage::default(),
    };
    let mut saw_meta = false;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match value.get("type").and_then(|value| value.as_str()) {
            Some("meta") => {
                if let Some(meta) = value.get("session") {
                    if let Some(id) = meta.get("id").and_then(|value| value.as_str()) {
                        session.id = id.to_string();
                    }
                    if let Some(cwd) = meta.get("cwd").and_then(|value| value.as_str()) {
                        session.cwd = PathBuf::from(cwd);
                    }
                    if let Some(model) = meta.get("model").and_then(|value| value.as_str()) {
                        session.model = model.to_string();
                    }
                    if let Some(agent) = meta.get("agent").and_then(|value| value.as_str()) {
                        session.agent = agent.to_string();
                    }
                    if let Some(title) = meta.get("title").and_then(|value| value.as_str()) {
                        session.title = Some(title.to_string());
                    }
                    if let Some(created) = meta.get("createdAt").and_then(|value| value.as_str()) {
                        if let Ok(parsed) = DateTime::parse_from_rfc3339(created) {
                            session.created_at = parsed.with_timezone(&Utc);
                        }
                    }
                    saw_meta = true;
                }
            }
            Some("message") => {
                if let Some(message) = value.get("message") {
                    if let Ok(message) = serde_json::from_value::<Message>(message.clone()) {
                        if let (Some(display), Some(call_id)) =
                            (value.get("display"), message.tool_call_id.clone())
                        {
                            if let Ok(display) =
                                serde_json::from_value::<ToolDisplay>(display.clone())
                            {
                                session.tool_meta.insert(call_id, display);
                            }
                        }
                        session.messages.push(message);
                    }
                }
            }
            Some("summary") => {
                if let Some(summary) = value.get("summary").and_then(|value| value.as_str()) {
                    session.summary = Some(summary.to_string());
                }
            }
            Some("usage") => {
                if let Some(usage) = value.get("usage") {
                    if let Ok(usage) = serde_json::from_value::<Usage>(usage.clone()) {
                        session.usage = usage;
                    }
                }
            }
            _ => {}
        }
    }

    if !saw_meta {
        // 没有 meta 行时用文件名与修改时间兜底。
        session.created_at = modified_time(path).unwrap_or(now);
    }
    if session.title.is_none() {
        session.title = session
            .messages
            .iter()
            .find(|message| message.role == Role::User)
            .map(|message| truncate_title(&message.content));
    }
    Ok(session)
}

fn modified_time(path: &Path) -> Option<DateTime<Utc>> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Utc>::from(modified))
}

fn summary_of(path: &Path) -> Option<SessionSummary> {
    let session = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_transcript(&text, path).ok())?;
    let modified: SystemTime = std::fs::metadata(path).ok()?.modified().ok()?;
    let modified: DateTime<Local> = DateTime::from(modified);
    let updated = modified;
    Some(SessionSummary {
        id: session.id.clone(),
        path: path.to_path_buf(),
        modified,
        updated,
        messages: session.messages.len(),
        title: session.display_title(),
        preview: session.preview(),
        model: session.model,
        agent: session.agent,
        total_tokens: session.usage.total_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (TranscriptStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-session-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (TranscriptStore::new(&dir), dir)
    }

    fn sample_session() -> Session {
        Session::new("/work", "deepseek-v4-pro", "general-purpose")
    }

    #[test]
    fn new_session_has_uuid_and_timestamps() {
        let session = sample_session();
        assert_eq!(session.id.len(), 36);
        assert!(session.messages.is_empty());
        assert_eq!(session.usage.total_tokens, 0);
    }

    #[test]
    fn push_sets_title_from_first_user_message() {
        let mut session = sample_session();
        session.push_user("帮我审计这个仓库的安全问题");
        assert_eq!(session.title.as_deref(), Some("帮我审计这个仓库的安全问题"));
        assert_eq!(session.messages.len(), 1);
    }

    #[test]
    fn title_is_truncated() {
        let mut session = sample_session();
        session.push_user("x".repeat(200));
        assert!(session.title.unwrap().chars().count() <= 46);
    }

    #[test]
    fn api_messages_skip_system_roles() {
        let mut session = sample_session();
        session.push(Message::system("本地提示"));
        session.push_user("hi");
        session.push(Message::assistant("hello"));
        let api = session.api_messages();
        assert_eq!(api.len(), 2);
        assert_eq!(api[0].role, "user");
        assert_eq!(api[1].role, "assistant");
    }

    #[test]
    fn create_and_load_round_trip() {
        let (store, dir) = temp_store();
        let mut session = sample_session();
        session.push_user("你好");
        session.push(Message::assistant("在"));
        session.add_usage(Usage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
        });
        store.create(&session).unwrap();
        store
            .append_message(&session, &session.messages[0], None)
            .unwrap();
        store
            .append_message(&session, &session.messages[1], None)
            .unwrap();
        let path = store.save(&session).unwrap();
        let loaded = store.load(&path).unwrap();
        assert_eq!(loaded.id, session.id);
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[0].content, "你好");
        assert_eq!(loaded.usage.total_tokens, 15);
        assert_eq!(loaded.model, "deepseek-v4-pro");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_id_finds_session() {
        let (store, dir) = temp_store();
        let session = sample_session();
        store.save(&session).unwrap();
        let loaded = store.load_id(&session.id).unwrap();
        assert_eq!(loaded.id, session.id);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn list_orders_by_update_time() {
        let (store, dir) = temp_store();
        let mut older = sample_session();
        older.push_user("first");
        store.save(&older).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        let mut newer = sample_session();
        newer.push_user("second");
        store.save(&newer).unwrap();
        let list = store.list(10);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, newer.id);
        assert_eq!(list[0].preview, "second");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn latest_returns_most_recent() {
        let (store, dir) = temp_store();
        assert!(store.latest().is_none());
        let session = sample_session();
        store.save(&session).unwrap();
        assert_eq!(store.latest().unwrap().id, session.id);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_store_lists_nothing() {
        let (store, dir) = temp_store();
        assert!(store.list(10).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_lines_are_skipped() {
        let (store, dir) = temp_store();
        let session = sample_session();
        let path = store.save(&session).unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("not json\n{\"type\":\"message\"}\n");
        std::fs::write(&path, text).unwrap();
        assert!(store.load(&path).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn compaction_keeps_summary_and_clears_messages() {
        let mut session = sample_session();
        session.push_user("很多对话");
        session.apply_compaction("要点一二三".into());
        assert_eq!(session.summary.as_deref(), Some("要点一二三"));
        assert!(session.messages.is_empty());
    }

    #[test]
    fn summary_survives_save_and_load() {
        let (store, dir) = temp_store();
        let mut session = sample_session();
        session.apply_compaction("摘要".into());
        store.save(&session).unwrap();
        let loaded = store.load_id(&session.id).unwrap();
        assert_eq!(loaded.summary.as_deref(), Some("摘要"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn preview_falls_back_when_empty() {
        let session = sample_session();
        assert_eq!(session.preview(), "(空会话)");
    }

    #[test]
    fn display_title_falls_back_to_short_id() {
        let session = sample_session();
        assert!(session.display_title().starts_with("会话 "));
    }

    #[test]
    fn transcript_path_uses_session_id() {
        let store = TranscriptStore::new("/tmp/x");
        assert_eq!(store.path_for("abc"), PathBuf::from("/tmp/x/abc.jsonl"));
    }
}
