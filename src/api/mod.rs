//! API 层：数据类型与 DeepSeek / OpenAI 兼容客户端。

pub mod client;
pub mod types;

pub use client::{ApiClient, ApiConfig, StreamEvent, DEFAULT_MAX_TOKENS, DEFAULT_TEMPERATURE};
