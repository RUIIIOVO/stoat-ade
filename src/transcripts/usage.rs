//! The latest request occupies the context window. Session totals also
//! include prior requests and cached tokens reused on every turn.
use serde_json::Value;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub limit: Option<u64>,
}

impl Usage {
    pub(super) fn codex(info: &Value) -> Option<Self> {
        let last = &info["last_token_usage"];
        let used = last["total_tokens"].as_u64().or_else(|| {
            last["input_tokens"]
                .as_u64()?
                .checked_add(last["output_tokens"].as_u64()?)
        })?;
        Some(Self {
            used,
            limit: info["model_context_window"].as_u64().filter(|n| *n > 0),
        })
    }

    pub(super) fn pi(message: &Value) -> Option<Self> {
        let u = &message["usage"];
        let used = u["totalTokens"].as_u64().filter(|v| *v > 0).or_else(|| {
            ["input", "output", "cacheRead", "cacheWrite"]
                .into_iter()
                .try_fold(0u64, |n, k| n.checked_add(u[k].as_u64().unwrap_or(0)))
        })?;
        let limit = message["contextWindow"]
            .as_u64()
            .or_else(|| u["contextWindow"].as_u64())
            .filter(|v| *v > 0);
        (used > 0).then_some(Self { used, limit })
    }

    pub(super) fn claude(message: &Value) -> Option<Self> {
        let u = &message["usage"];
        let mut used = u["input_tokens"].as_u64()?;
        for key in [
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
            "output_tokens",
        ] {
            used = used.checked_add(u[key].as_u64().unwrap_or_default())?;
        }
        // Providers can map an alias to different context sizes.
        let limit = u["context_window"]
            .as_u64()
            .or_else(|| message["context_window"]["context_window_size"].as_u64())
            .filter(|n| *n > 0);
        (used > 0).then_some(Self { used, limit })
    }
}

#[test]
fn last_request_not_cumulative_usage() {
    use serde_json::json;
    assert_eq!(
        Usage::codex(&json!({"total_token_usage":{"total_tokens":99000},
        "last_token_usage":{"total_tokens":1700,"cached_input_tokens":200},
        "model_context_window":128000})),
        Some(Usage {
            used: 1700,
            limit: Some(128000)
        })
    );
    assert_eq!(
        Usage::claude(&json!({"usage":{"input_tokens":40,"output_tokens":6,
        "cache_read_input_tokens":200,"cache_creation_input_tokens":10}})),
        Some(Usage {
            used: 256,
            limit: None
        })
    );
}
