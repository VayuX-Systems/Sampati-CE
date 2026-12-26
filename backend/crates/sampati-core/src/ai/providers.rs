use std::time::Duration;

use serde_json::json;

#[derive(Debug, Clone)]
pub struct AiProviderConfig {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub timeout_seconds: u64,
    pub enabled: bool,
}

impl AiProviderConfig {
    pub fn is_active(&self) -> bool {
        if !self.enabled {
            return false;
        }
        match self.provider.as_str() {
            "none" | "" => false,
            "ollama" => !self.model.trim().is_empty(),
            "openai" | "anthropic" => {
                !self.model.trim().is_empty() && !self.api_key.trim().is_empty()
            }
            _ => false,
        }
    }
}

pub async fn generate_completion(
    cfg: &AiProviderConfig,
    system_prompt: &str,
    user_prompt: &str,
) -> Result<String, String> {
    if !cfg.is_active() {
        return Err("AI provider is not configured or disabled".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_seconds.max(5)))
        .build()
        .map_err(|e| format!("Failed initializing HTTP client: {e}"))?;

    match cfg.provider.as_str() {
        "openai" => {
            let base = if cfg.base_url.trim().is_empty() {
                "https://api.openai.com/v1"
            } else {
                cfg.base_url.trim().trim_end_matches('/')
            };
            let resp = client
                .post(format!("{base}/chat/completions"))
                .bearer_auth(&cfg.api_key)
                .json(&json!({
                    "model": cfg.model,
                    "temperature": 0.2,
                    "messages": [
                        { "role": "system", "content": system_prompt },
                        { "role": "user", "content": user_prompt }
                    ]
                }))
                .send()
                .await
                .map_err(|e| format!("OpenAI request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("OpenAI HTTP {}", resp.status()));
            }
            let body: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid OpenAI JSON: {e}"))?;
            body["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "Missing completion text in OpenAI response".to_string())
        }
        "anthropic" => {
            let base = if cfg.base_url.trim().is_empty() {
                "https://api.anthropic.com"
            } else {
                cfg.base_url.trim().trim_end_matches('/')
            };
            let resp = client
                .post(format!("{base}/v1/messages"))
                .header("x-api-key", &cfg.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": cfg.model,
                    "max_tokens": 900,
                    "system": system_prompt,
                    "messages": [
                        { "role": "user", "content": user_prompt }
                    ]
                }))
                .send()
                .await
                .map_err(|e| format!("Anthropic request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Anthropic HTTP {}", resp.status()));
            }
            let body: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid Anthropic JSON: {e}"))?;
            body["content"][0]["text"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "Missing completion text in Anthropic response".to_string())
        }
        "ollama" => {
            let base = if cfg.base_url.trim().is_empty() {
                "http://localhost:11434"
            } else {
                cfg.base_url.trim().trim_end_matches('/')
            };
            let combined = format!("{system_prompt}\n\n{user_prompt}");
            let resp = client
                .post(format!("{base}/api/generate"))
                .json(&json!({
                    "model": cfg.model,
                    "prompt": combined,
                    "stream": false
                }))
                .send()
                .await
                .map_err(|e| format!("Ollama request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Ollama HTTP {}", resp.status()));
            }
            let body: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid Ollama JSON: {e}"))?;
            body["response"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "Missing response field from Ollama".to_string())
        }
        other => Err(format!("Unsupported AI provider '{other}'")),
    }
}
