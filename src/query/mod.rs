//! 查询层：系统提示词构建、智能体循环、上下文压缩。

pub mod engine;
pub mod prompt;

pub use engine::{
    persist_allow_rule, run_turn, EngineEvent, PermissionReply, PermissionRequest, TurnRequest,
};

use crate::api::client::ApiClient;
use crate::api::types::{ApiMessage, Message, Role, Usage};
use crate::session::Session;

/// 生成上下文压缩摘要。
///
/// 把当前会话的全部对话交给模型，要求它压成一份「继续工作所需的最小上下文」。
pub async fn compact_session(
    api: &ApiClient,
    session: &Session,
) -> Result<(String, Usage), String> {
    if session.messages.is_empty() {
        return Err("当前会话没有内容可压缩".into());
    }
    let transcript = session_transcript(session);
    let transcript = crate::tools::truncate_middle(&transcript, 80_000);

    let messages = vec![
        ApiMessage {
            role: "system".into(),
            content: "你负责压缩一次进攻性安全会话的上下文。保留：目标与范围、已确认的事实与证据、已执行的命令及结论、未完成的待办、关键文件路径。删除寒暄与重复内容。用中文分点输出，不超过 600 字。不要编造未出现的信息。".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ApiMessage {
            role: "user".into(),
            content: format!("请压缩以下会话：\n{transcript}"),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
    ];

    let (summary, usage) = api.complete(messages, 0.2, 2000).await?;
    let summary = summary.trim().to_string();
    if summary.is_empty() {
        return Err("模型返回了空摘要".into());
    }
    Ok((summary, usage))
}

/// 把会话拼成纯文本（压缩 / 摘要共用）。
fn session_transcript(session: &Session) -> String {
    let mut transcript = String::new();
    for message in &session.messages {
        match message.role {
            Role::User => {
                transcript.push_str(&format!("\n[用户]\n{}\n", message.content));
            }
            Role::Assistant => {
                if !message.content.trim().is_empty() {
                    transcript.push_str(&format!("\n[助手]\n{}\n", message.content));
                }
                if let Some(calls) = &message.tool_calls {
                    let names: Vec<String> = calls
                        .iter()
                        .map(|call| format!("{}({})", call.function.name, call.function.arguments))
                        .collect();
                    transcript.push_str(&format!("\n[工具调用]\n{}\n", names.join("\n")));
                }
            }
            Role::Tool => {
                transcript.push_str(&format!(
                    "\n[工具结果 {}]\n{}\n",
                    message.tool_call_id.clone().unwrap_or_default(),
                    message.content
                ));
            }
            Role::System => {}
        }
    }
    transcript
}

/// 生成一句话会话摘要（`/recap`）。
pub async fn recap_session(api: &ApiClient, session: &Session) -> Result<String, String> {
    if session.messages.is_empty() {
        return Err("当前会话没有内容可摘要".into());
    }
    let transcript = crate::tools::truncate_middle(&session_transcript(session), 40_000);
    let messages = vec![
        ApiMessage {
            role: "system".into(),
            content: "用一句中文总结这次会话当前的进展（不超过 60 字）。只陈述事实：目标、已完成、下一步；不要寒暄，不要编造。".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ApiMessage {
            role: "user".into(),
            content: format!("会话内容：\n{transcript}"),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
    ];
    let (summary, _usage) = api.complete(messages, 0.3, 200).await?;
    let summary = summary.trim().to_string();
    if summary.is_empty() {
        Err("模型返回了空摘要".into())
    } else {
        Ok(summary)
    }
}

/// 把压缩摘要写回会话（清空旧消息）。
pub fn apply_compaction(session: &mut Session, summary: String) {
    session.apply_compaction(summary);
}

/// 为会话生成一条本地 System 提示（不会发送给模型）。
pub fn local_notice(content: impl Into<String>) -> Message {
    Message::system(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::client::{ApiClient, ApiConfig};

    fn client() -> ApiClient {
        ApiClient::new(ApiConfig::new("http://127.0.0.1:1", "k", "m"))
    }

    #[tokio::test]
    async fn compact_empty_session_is_error() {
        let session = Session::new("/tmp", "m", "general-purpose");
        let error = compact_session(&client(), &session).await.unwrap_err();
        assert!(error.contains("没有内容"));
    }

    #[tokio::test]
    async fn recap_empty_session_is_error() {
        let session = Session::new("/tmp", "m", "general-purpose");
        let error = recap_session(&client(), &session).await.unwrap_err();
        assert!(error.contains("没有内容"));
    }

    #[test]
    fn apply_compaction_keeps_summary() {
        let mut session = Session::new("/tmp", "m", "general-purpose");
        session.push_user("hello");
        apply_compaction(&mut session, "摘要内容".into());
        assert_eq!(session.summary.as_deref(), Some("摘要内容"));
        assert!(session.messages.is_empty());
    }

    #[test]
    fn local_notice_is_system_role() {
        let notice = local_notice("已切换模型");
        assert_eq!(notice.role, Role::System);
    }
}
