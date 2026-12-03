//! API 客户端 —— DeepSeek / OpenAI 兼容的 Chat Completions 客户端。
//!
//! 支持两种调用方式：
//!
//! - [`ApiClient::stream`]：SSE 流式输出，用于交互式会话与无头模式；
//! - [`ApiClient::complete`]：一次性返回，用于上下文压缩等内部任务。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::mpsc::UnboundedSender;

use crate::api::types::{
    ApiMessage, BalanceInfo, ChatCompletionRequest, ChatCompletionResponse, StreamResponse, Tool,
    ToolCall, ToolFunction, Usage,
};

/// 默认温度。
pub const DEFAULT_TEMPERATURE: f32 = 0.7;
/// 默认最大输出 token。
pub const DEFAULT_MAX_TOKENS: u32 = 8192;

/// API 连接配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    /// 端点，如 `https://api.deepseek.com`。
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl ApiConfig {
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            model: model.into(),
        }
    }
}

/// 流式事件。
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// 开始输出（已建立连接）。
    Start,
    /// 文本增量。
    Text(String),
    /// 本轮的工具调用（流结束后一次性给出）。
    ToolCalls(Vec<ToolCall>),
    /// 正常结束，附 usage。
    Done(Usage),
    /// 出错。
    Error(String),
}

/// API 客户端。
#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    config: ApiConfig,
}

impl std::fmt::Debug for ApiClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApiClient")
            .field("base_url", &self.config.base_url)
            .field("model", &self.config.model)
            .finish_non_exhaustive()
    }
}

impl ApiClient {
    pub fn new(config: ApiConfig) -> Self {
        Self {
            http: reqwest::Client::new(),
            config,
        }
    }

    pub fn config(&self) -> &ApiConfig {
        &self.config
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    pub fn set_model(&mut self, model: impl Into<String>) {
        self.config.model = model.into();
    }

    pub fn has_key(&self) -> bool {
        !self.config.api_key.trim().is_empty()
    }

    /// 仅在配置了密钥时附加 `Authorization`；OpenCode 免费模型使用 `public` 公钥。
    fn authed(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.config.api_key.trim().is_empty() {
            request
        } else {
            request.bearer_auth(self.config.api_key.trim())
        }
    }

    /// 查询账户余额。
    pub async fn check_balance(&self) -> Result<BalanceInfo, String> {
        let url = format!("{}/user/balance", self.config.base_url);
        let response = self
            .authed(self.http.get(&url))
            .send()
            .await
            .map_err(|error| format!("余额查询失败：{error}"))?;
        if !response.status().is_success() {
            return Err(format!("余额查询失败：HTTP {}", response.status().as_u16()));
        }
        response
            .json::<BalanceInfo>()
            .await
            .map_err(|error| format!("余额响应解析失败：{error}"))
    }

    /// 发起流式请求，事件通过 `tx` 回传。
    ///
    /// 这是一个「即发即忘」的接口：内部 spawn 一个任务，调用方通过通道消费事件。
    pub fn stream(
        &self,
        messages: Vec<ApiMessage>,
        tools: Option<Vec<Tool>>,
        temperature: f32,
        tx: UnboundedSender<StreamEvent>,
        cancel: Arc<AtomicBool>,
    ) {
        let client = self.clone();
        tokio::spawn(async move {
            let result = client
                .stream_inner(messages, tools, temperature, &tx, &cancel)
                .await;
            if let Err(error) = result {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(StreamEvent::Error(error));
                }
            }
        });
    }

    async fn stream_inner(
        &self,
        messages: Vec<ApiMessage>,
        tools: Option<Vec<Tool>>,
        temperature: f32,
        tx: &UnboundedSender<StreamEvent>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let request = ChatCompletionRequest {
            model: self.config.model.clone(),
            messages,
            tools,
            temperature: Some(temperature),
            max_tokens: Some(DEFAULT_MAX_TOKENS),
            stream: true,
        };
        let url = format!("{}/chat/completions", self.config.base_url);

        let response = self
            .authed(self.http.post(&url))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|error| format!("HTTP 请求失败：{error}"))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(api_error(status.as_u16(), &body, &self.config.base_url));
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let _ = tx.send(StreamEvent::Start);

        let mut stream = response.bytes_stream();
        let mut buffer: Vec<u8> = Vec::new();
        let mut pending: Vec<PendingToolCall> = Vec::new();
        let mut usage = Usage::default();
        let mut body = String::new();

        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let chunk = chunk.map_err(|error| format!("流读取错误：{error}"))?;
            buffer.extend_from_slice(&chunk);
            while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                let raw: Vec<u8> = buffer.drain(..=position).collect();
                let line = String::from_utf8_lossy(&raw);
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    return finish(pending, usage, tx);
                }
                let Ok(parsed) = serde_json::from_str::<StreamResponse>(data) else {
                    continue;
                };
                if let Some(chunk_usage) = parsed.usage {
                    usage = chunk_usage;
                }
                for choice in parsed.choices {
                    if let Some(content) = choice.delta.content {
                        body.push_str(&content);
                        let _ = tx.send(StreamEvent::Text(content));
                    }
                    if let Some(deltas) = choice.delta.tool_calls {
                        for delta in deltas {
                            apply_tool_call_delta(&mut pending, &delta);
                        }
                    }
                }
            }
        }

        finish(pending, usage, tx)
    }

    /// 非流式补全（用于上下文压缩、标题生成等）。
    pub async fn complete(
        &self,
        messages: Vec<ApiMessage>,
        temperature: f32,
        max_tokens: u32,
    ) -> Result<(String, Usage), String> {
        let request = ChatCompletionRequest {
            model: self.config.model.clone(),
            messages,
            tools: None,
            temperature: Some(temperature),
            max_tokens: Some(max_tokens),
            stream: false,
        };
        let url = format!("{}/chat/completions", self.config.base_url);
        let response = self
            .authed(self.http.post(&url))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|error| format!("HTTP 请求失败：{error}"))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(api_error(status.as_u16(), &body, &self.config.base_url));
        }
        let parsed: ChatCompletionResponse = response
            .json()
            .await
            .map_err(|error| format!("响应解析失败：{error}"))?;
        let usage = parsed.usage.unwrap_or_default();
        let content = parsed
            .choices
            .into_iter()
            .next()
            .map(|choice| choice.message.content)
            .unwrap_or_default();
        Ok((content, usage))
    }
}

fn finish(
    pending: Vec<PendingToolCall>,
    usage: Usage,
    tx: &UnboundedSender<StreamEvent>,
) -> Result<(), String> {
    let calls = assemble_tool_calls(pending);
    if !calls.is_empty() {
        let _ = tx.send(StreamEvent::ToolCalls(calls));
    }
    let _ = tx.send(StreamEvent::Done(usage));
    Ok(())
}

fn api_error(status: u16, body: &str, base_url: &str) -> String {
    if base_url.contains("opencode.ai") {
        if status == 429 || body.contains("FreeUsageLimitError") {
            if let Some(ms) = opencode_retry_after(body) {
                let hours = (ms as f64 / 3_600_000.0).ceil() as u64;
                return format!(
                    "OpenCode 免费模型额度已限流（429）：约 {hours} 小时后恢复，期间请改用其他模型。"
                );
            }
            return "OpenCode 免费模型额度已限流（429）：免费池很小且按 IP 共享，请稍后重试或改用其他模型。"
                .to_string();
        }
        if status == 401 {
            return "OpenCode 免费模型鉴权失败（401）：请重试；如配置了 OPENCODE_API_KEY，请检查是否有效。"
                .to_string();
        }
    }
    format!("API 返回错误 {status}：{}", truncate(body, 400))
}

/// 从 OpenCode 错误体里读取 `retryAfterMs`。
fn opencode_retry_after(body: &str) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .get("retryAfterMs")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            value
                .get("error")
                .and_then(|error| error.get("retryAfterMs"))
                .and_then(serde_json::Value::as_u64)
        })
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}…")
    }
}

/// 累积中的工具调用（流式参数分片）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// 把流式分片写入累积状态。
pub fn apply_tool_call_delta(
    pending: &mut Vec<PendingToolCall>,
    delta: &crate::api::types::StreamToolCallDelta,
) {
    let index = delta.index;
    while pending.len() <= index {
        pending.push(PendingToolCall::default());
    }
    let slot = &mut pending[index];
    if let Some(id) = &delta.id {
        if !id.is_empty() {
            slot.id = id.clone();
        }
    }
    if let Some(function) = &delta.function {
        if let Some(name) = &function.name {
            if !name.is_empty() {
                slot.name = name.clone();
            }
        }
        if let Some(arguments) = &function.arguments {
            slot.arguments.push_str(arguments);
        }
    }
}

/// 把累积状态转成 API 的 [`ToolCall`] 列表。
pub fn assemble_tool_calls(pending: Vec<PendingToolCall>) -> Vec<ToolCall> {
    pending
        .into_iter()
        .filter(|call| !call.name.is_empty())
        .map(|call| ToolCall {
            id: if call.id.is_empty() {
                format!("call_{}", uuid::Uuid::new_v4())
            } else {
                call.id
            },
            call_type: "function".into(),
            function: ToolFunction {
                name: call.name,
                arguments: if call.arguments.trim().is_empty() {
                    "{}".into()
                } else {
                    call.arguments
                },
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{StreamFunctionDelta, StreamToolCallDelta};
    use serde_json::json;

    fn delta(
        index: usize,
        id: Option<&str>,
        name: Option<&str>,
        args: Option<&str>,
    ) -> StreamToolCallDelta {
        StreamToolCallDelta {
            index,
            id: id.map(str::to_string),
            function: Some(StreamFunctionDelta {
                name: name.map(str::to_string),
                arguments: args.map(str::to_string),
            }),
        }
    }

    #[test]
    fn tool_call_delta_accumulates_arguments() {
        let mut pending = Vec::new();
        apply_tool_call_delta(
            &mut pending,
            &delta(0, Some("call_1"), Some("Read"), Some("{\"file_")),
        );
        apply_tool_call_delta(&mut pending, &delta(0, None, None, Some("path\":\"a\"}")));
        let calls = assemble_tool_calls(pending);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].function.name, "Read");
        assert_eq!(calls[0].function.arguments, "{\"file_path\":\"a\"}");
    }

    #[test]
    fn parallel_tool_calls_use_index() {
        let mut pending = Vec::new();
        apply_tool_call_delta(&mut pending, &delta(0, Some("a"), Some("Read"), Some("{}")));
        apply_tool_call_delta(&mut pending, &delta(1, Some("b"), Some("Grep"), Some("{}")));
        let calls = assemble_tool_calls(pending);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].function.name, "Grep");
    }

    #[test]
    fn empty_arguments_become_object() {
        let mut pending = Vec::new();
        apply_tool_call_delta(&mut pending, &delta(0, Some("a"), Some("LS"), None));
        let calls = assemble_tool_calls(pending);
        assert_eq!(calls[0].function.arguments, "{}");
    }

    #[test]
    fn nameless_calls_are_dropped() {
        let mut pending = Vec::new();
        apply_tool_call_delta(&mut pending, &delta(0, Some("a"), None, Some("{}")));
        assert!(assemble_tool_calls(pending).is_empty());
    }

    #[test]
    fn missing_id_is_generated() {
        let mut pending = Vec::new();
        apply_tool_call_delta(&mut pending, &delta(0, None, Some("Read"), Some("{}")));
        let calls = assemble_tool_calls(pending);
        assert!(calls[0].id.starts_with("call_"));
    }

    #[test]
    fn config_trims_trailing_slash_and_has_key() {
        let config = ApiConfig::new("https://api.deepseek.com/", "sk-x", "m");
        assert_eq!(config.base_url, "https://api.deepseek.com");
        let client = ApiClient::new(config);
        assert!(client.has_key());
        assert_eq!(client.model(), "m");
    }

    #[test]
    fn client_without_key_reports_missing() {
        let client = ApiClient::new(ApiConfig::new("https://x", "  ", "m"));
        assert!(!client.has_key());
    }

    #[test]
    fn set_model_updates_config() {
        let mut client = ApiClient::new(ApiConfig::new("https://x", "k", "a"));
        client.set_model("b");
        assert_eq!(client.model(), "b");
    }

    #[test]
    fn stream_response_parses_text_and_usage() {
        let raw = json!({
            "id": "1", "object": "chat.completion.chunk", "created": 0, "model": "m",
            "choices": [{"index": 0, "delta": {"content": "你好"}, "finish_reason": null}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5}
        })
        .to_string();
        let parsed: StreamResponse = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed.choices[0].delta.content.as_deref(), Some("你好"));
        assert_eq!(parsed.usage.unwrap().total_tokens, 5);
    }

    #[test]
    fn opencode_free_limit_error_is_chinese() {
        let error = api_error(
            429,
            r#"{"type":"error","error":{"type":"FreeUsageLimitError","message":"Free usage limit reached."}}"#,
            "https://opencode.ai/inference/openai/v1",
        );
        assert!(error.contains("额度已限流"));
        assert!(!error.contains("OpenCode Go"));
        assert!(!error.contains("subscribe"));
    }

    #[test]
    fn opencode_rate_limit_reports_retry_window() {
        let error = api_error(
            429,
            r#"{"_tag":"ProviderRequestError","reason":"rate_limit","status":429,"retryAfterMs":42919000}"#,
            "https://opencode.ai/inference/openai/v1",
        );
        assert!(error.contains("约 12 小时后恢复"), "{error}");
    }

    #[test]
    fn opencode_auth_error_is_chinese() {
        let error = api_error(
            401,
            r#"{"error":"invalid token"}"#,
            "https://opencode.ai/inference/openai/v1",
        );
        assert!(error.contains("鉴权失败"));
        assert!(!error.contains("OpenCode Go"));
    }

    #[test]
    fn deepseek_errors_keep_raw_body() {
        let error = api_error(
            400,
            r#"{"error":"bad request"}"#,
            "https://api.deepseek.com",
        );
        assert!(error.contains("bad request"));
    }
}
