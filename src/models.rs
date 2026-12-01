//! 模型目录 —— DeepSeek 官方模型 + OpenCode 免费模型。
//!
//! 每个模型预设声明它的 provider、API 端点、定价与是否为免费/兼容名。
//! 选择模型时同时切换 base URL 与 API Key，避免把 DeepSeek 的 Key 发到
//! OpenCode 端点（或反过来）。
//!
//! 数据来源：
//! - DeepSeek Models & Pricing（2026-12）：`deepseek-flash`、`deepseek-v4-pro`，
//!   以及仍被接受的 legacy 名称；
//! - OpenCode Models 目录（`https://opencode.ai/inference/v1/models`）中
//!   `cost.text.*.price == 0` 的 chat 模型。

use crate::api::types::Pricing;
use crate::config::settings::Settings;

/// 模型提供方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// DeepSeek 官方 API。
    DeepSeek,
    /// OpenCode 免费模型（`https://opencode.ai/inference/openai/v1`）。
    OpenCode,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Provider::DeepSeek => "DeepSeek",
            Provider::OpenCode => "OpenCode",
        }
    }
}

/// 一个模型预设。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPreset {
    /// 发送给 API 的 model 名。
    pub id: &'static str,
    /// 菜单展示名。
    pub label: &'static str,
    pub provider: Provider,
    /// 是否免费。
    pub free: bool,
    /// 是否为旧版兼容名（可能随时退役）。
    pub legacy: bool,
    /// 额外别名（`/model flash` 这类短名）。
    pub aliases: &'static [&'static str],
    /// 输入/输出价格（DeepSeek 沿用项目原有 CNY 估算；免费模型为 0）。
    pub pricing: Pricing,
}

/// OpenCode 的 OpenAI 兼容端点。
pub const OPENCODE_BASE_URL: &str = "https://opencode.ai/inference/openai/v1";

/// OpenCode 免费模型使用的公共鉴权值（无需注册或 API Key）。
pub const OPENCODE_PUBLIC_KEY: &str = "public";

/// 项目默认定价（CNY / 百万 token），用于没有预设的模型。
pub const DEFAULT_PRICING: Pricing = Pricing {
    prompt_price_per_m: 2.0,
    completion_price_per_m: 8.0,
};

const FREE: Pricing = Pricing {
    prompt_price_per_m: 0.0,
    completion_price_per_m: 0.0,
};

const DEEPSEEK: Pricing = DEFAULT_PRICING;

/// 模型目录。
pub const CATALOG: &[ModelPreset] = &[
    // ---- DeepSeek 官方 ----
    ModelPreset {
        id: "deepseek-v4-pro",
        label: "DeepSeek V4 Pro",
        provider: Provider::DeepSeek,
        free: false,
        legacy: false,
        aliases: &["pro"],
        pricing: DEEPSEEK,
    },
    ModelPreset {
        id: "deepseek-flash",
        label: "DeepSeek Flash (V4.1)",
        provider: Provider::DeepSeek,
        free: false,
        legacy: false,
        aliases: &["flash"],
        pricing: DEEPSEEK,
    },
    ModelPreset {
        id: "deepseek-v4-flash",
        label: "DeepSeek V4 Flash",
        provider: Provider::DeepSeek,
        free: false,
        legacy: true,
        aliases: &[],
        pricing: DEEPSEEK,
    },
    ModelPreset {
        id: "deepseek-v4-flash-vision-exp",
        label: "DeepSeek V4 Flash Vision",
        provider: Provider::DeepSeek,
        free: false,
        legacy: true,
        aliases: &[],
        pricing: DEEPSEEK,
    },
    ModelPreset {
        id: "deepseek-chat",
        label: "DeepSeek Chat",
        provider: Provider::DeepSeek,
        free: false,
        legacy: true,
        aliases: &[],
        pricing: DEEPSEEK,
    },
    ModelPreset {
        id: "deepseek-reasoner",
        label: "DeepSeek Reasoner",
        provider: Provider::DeepSeek,
        free: false,
        legacy: true,
        aliases: &[],
        pricing: DEEPSEEK,
    },
    // ---- OpenCode 免费模型 ----
    ModelPreset {
        id: "deepseek-v4.1-flash-free",
        label: "DeepSeek V4.1 Flash",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "big-pickle",
        label: "Big Pickle",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &["pickle"],
        pricing: FREE,
    },
    ModelPreset {
        id: "mimo-v2.6-flash-free",
        label: "MiMo V2.6 Flash",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "nemotron-3.5-lightning-free",
        label: "Nemotron 3.5 Lightning",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "nemotron-3.5-super-vl-free",
        label: "Nemotron 3.5 Super VL",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "flint-40b-free",
        label: "Flint 40B",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "hy4-flash-free",
        label: "Hy4 Flash",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "seaglass-alpha-free",
        label: "Seaglass Alpha",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "iceman-free",
        label: "Iceman",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
    ModelPreset {
        id: "beam-free",
        label: "Beam",
        provider: Provider::OpenCode,
        free: true,
        legacy: false,
        aliases: &[],
        pricing: FREE,
    },
];

/// 按 ID、展示名或别名查找模型（忽略大小写）。
pub fn find(model: &str) -> Option<&'static ModelPreset> {
    let model = model.trim().to_lowercase();
    CATALOG.iter().find(|preset| {
        preset.id.eq_ignore_ascii_case(&model)
            || preset.label.eq_ignore_ascii_case(&model)
            || preset
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(&model))
    })
}

/// 模型所属 provider（未知模型按 DeepSeek/自定义端点处理）。
pub fn provider(model: &str) -> Provider {
    find(model)
        .map(|preset| preset.provider)
        .unwrap_or(Provider::DeepSeek)
}

/// 是否 OpenCode 模型。
pub fn is_opencode(model: &str) -> bool {
    provider(model) == Provider::OpenCode
}

/// 模型定价。
pub fn pricing(model: &str) -> Pricing {
    find(model)
        .map(|preset| preset.pricing)
        .unwrap_or(DEFAULT_PRICING)
}

/// 解析后的连接信息。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedModel {
    pub preset: Option<&'static ModelPreset>,
    pub provider: Provider,
    pub id: String,
    pub base_url: String,
    pub api_key: String,
    /// 是否缺少该 provider 需要的 Key。
    pub missing_key: bool,
}

/// 根据模型与配置解析 base URL 和 Key。
///
/// - DeepSeek / 未知模型：使用配置里的 `apiBase` / `apiKey`；
/// - OpenCode：固定使用 OpenCode 推理端点；默认公共 Key `public`（无需注册），
///   配置了 `OPENCODE_API_KEY` / `opencodeApiKey` 时优先使用。
pub fn resolve(
    model: &str,
    settings: &Settings,
    fallback_base_url: &str,
    fallback_key: &str,
) -> ResolvedModel {
    let preset = find(model);
    let provider = preset
        .map(|preset| preset.provider)
        .unwrap_or(Provider::DeepSeek);
    let id = preset.map(|preset| preset.id).unwrap_or(model).to_string();
    match provider {
        Provider::OpenCode => {
            let configured = settings.opencode_api_key();
            // OpenCode 免费模型默认使用公共 Key，无需注册；配置了个人 Key 时优先使用。
            let api_key = if configured.trim().is_empty() {
                OPENCODE_PUBLIC_KEY.to_string()
            } else {
                configured
            };
            ResolvedModel {
                preset,
                provider,
                id,
                base_url: OPENCODE_BASE_URL.to_string(),
                missing_key: false,
                api_key,
            }
        }
        Provider::DeepSeek => ResolvedModel {
            preset,
            provider,
            id,
            base_url: fallback_base_url.trim_end_matches('/').to_string(),
            api_key: fallback_key.to_string(),
            missing_key: fallback_key.trim().is_empty(),
        },
    }
}

/// 展示用标题：`label (id)`。
pub fn display_name(model: &str) -> String {
    find(model)
        .map(|preset| format!("{} ({})", preset.label, preset.id))
        .unwrap_or_else(|| model.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_all_deepseek_models() {
        for id in [
            "deepseek-v4-pro",
            "deepseek-flash",
            "deepseek-v4-flash",
            "deepseek-v4-flash-vision-exp",
            "deepseek-chat",
            "deepseek-reasoner",
        ] {
            let preset = find(id).unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(preset.provider, Provider::DeepSeek);
            assert_eq!(preset.id, id);
        }
    }

    #[test]
    fn catalog_contains_opencode_free_models() {
        for id in [
            "deepseek-v4.1-flash-free",
            "big-pickle",
            "mimo-v2.6-flash-free",
            "nemotron-3.5-lightning-free",
            "nemotron-3.5-super-vl-free",
            "flint-40b-free",
            "hy4-flash-free",
            "seaglass-alpha-free",
            "iceman-free",
            "beam-free",
        ] {
            let preset = find(id).unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(preset.provider, Provider::OpenCode);
            assert!(preset.free);
            assert_eq!(preset.pricing.completion_price_per_m, 0.0);
        }
    }

    #[test]
    fn find_supports_aliases_and_labels() {
        assert_eq!(find("flash").unwrap().id, "deepseek-flash");
        assert_eq!(find("pro").unwrap().id, "deepseek-v4-pro");
        assert_eq!(find("pickle").unwrap().id, "big-pickle");
        assert_eq!(find("Big Pickle").unwrap().id, "big-pickle");
        assert!(find("no-such-model").is_none());
    }

    #[test]
    fn resolve_opencode_uses_opencode_endpoint_and_key() {
        let settings = Settings {
            opencode_api_key: Some("oc_sk_test".into()),
            ..Settings::default()
        };
        let resolved = resolve(
            "big-pickle",
            &settings,
            "https://api.deepseek.com",
            "sk-deepseek",
        );
        assert_eq!(resolved.provider, Provider::OpenCode);
        assert_eq!(resolved.base_url, OPENCODE_BASE_URL);
        assert_eq!(resolved.api_key, "oc_sk_test");
        assert!(!resolved.missing_key);
    }

    #[test]
    fn resolve_deepseek_uses_configured_endpoint() {
        let settings = Settings::default();
        let resolved = resolve(
            "deepseek-flash",
            &settings,
            "https://proxy.example.com/",
            "sk-deepseek",
        );
        assert_eq!(resolved.provider, Provider::DeepSeek);
        assert_eq!(resolved.base_url, "https://proxy.example.com");
        assert_eq!(resolved.api_key, "sk-deepseek");
        assert_eq!(resolved.id, "deepseek-flash");
    }

    #[test]
    fn resolve_unknown_model_uses_configured_endpoint() {
        let settings = Settings::default();
        let resolved = resolve(
            "my-custom-model",
            &settings,
            "https://api.deepseek.com",
            "sk-x",
        );
        assert_eq!(resolved.provider, Provider::DeepSeek);
        assert_eq!(resolved.id, "my-custom-model");
        assert!(resolved.preset.is_none());
        assert!(find("my-custom-model").is_none());
    }

    #[test]
    fn opencode_without_key_uses_public_key() {
        let settings = Settings::default();
        let resolved = resolve("big-pickle", &settings, "https://api.deepseek.com", "");
        assert_eq!(resolved.api_key, OPENCODE_PUBLIC_KEY);
        assert!(!resolved.missing_key);
    }

    #[test]
    fn opencode_configured_key_overrides_public() {
        let settings = Settings {
            opencode_api_key: Some("oc_sk_test".into()),
            ..Settings::default()
        };
        let resolved = resolve("big-pickle", &settings, "https://api.deepseek.com", "");
        assert_eq!(resolved.api_key, "oc_sk_test");
    }

    #[test]
    fn pricing_is_free_for_opencode_models() {
        let free = pricing("deepseek-v4.1-flash-free");
        assert_eq!(free.prompt_price_per_m, 0.0);
        assert_eq!(free.completion_price_per_m, 0.0);
        assert_eq!(
            pricing("deepseek-v4-pro").prompt_price_per_m,
            DEFAULT_PRICING.prompt_price_per_m
        );
        assert_eq!(
            pricing("unknown").prompt_price_per_m,
            DEFAULT_PRICING.prompt_price_per_m
        );
    }

    #[test]
    fn provider_helpers() {
        assert!(is_opencode("big-pickle"));
        assert!(!is_opencode("deepseek-flash"));
        assert_eq!(provider("unknown"), Provider::DeepSeek);
        assert_eq!(Provider::OpenCode.label(), "OpenCode");
    }

    #[test]
    fn display_name_includes_id() {
        assert_eq!(
            display_name("deepseek-flash"),
            "DeepSeek Flash (V4.1) (deepseek-flash)"
        );
        assert_eq!(display_name("custom"), "custom");
    }
}
