use std::collections::BTreeMap;

use crate::db::compat::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::ai::pii_redactor::redact_indian_pii;
use crate::ai::providers::{AiProviderConfig, generate_completion};
use crate::ai::retrieval::{RetrievedControlMatch, search_controls, search_framework_chunks};
use crate::config::Settings;
use crate::contracts::redact_string;
use crate::core::audit::append_audit_event;
use crate::core::crypto::{KeyRing, decrypt_secret_for_org, store_encrypted_secret};
use crate::db::{Database, TenantScope, now_iso};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiStatusResponse {
    pub configured: bool,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub enabled: bool,
    pub assistive_only: bool,
    pub local_model_supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationDto {
    pub source: String,
    pub clause: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplainFindingResponse {
    pub assistive_only: bool,
    pub mode: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub explanation: String,
    pub citations: Vec<CitationDto>,
    pub pii_redacted_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MappingSuggestionDto {
    pub control_id: String,
    pub framework: String,
    pub title: String,
    pub score: f64,
    pub citations: Vec<CitationDto>,
    pub requires_human_confirmation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievedClauseDto {
    pub source: String,
    pub clause: String,
    pub text: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestMappingsResponse {
    pub assistive_only: bool,
    pub requires_human_confirmation: bool,
    pub mode: String,
    pub model: Option<String>,
    pub note: String,
    pub suggestions: Vec<MappingSuggestionDto>,
    pub retrieved_clauses: Vec<RetrievedClauseDto>,
    pub pii_redacted_counts: BTreeMap<String, usize>,
}

pub fn load_effective_ai_config(
    conn: &Connection,
    org_id: &str,
    settings: &Settings,
    keyring: &KeyRing,
) -> Result<(AiProviderConfig, bool, &'static str), String> {
    let row: Option<(String, String, String, Option<String>, i64)> = conn
        .query_row(
            "SELECT provider, model, base_url, api_key_secret_id, enabled FROM ai_provider_configs WHERE org_id = ?1",
            params![org_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| format!("Failed reading AI config: {e}"))?;

    if let Some((provider, model, base_url, secret_id, enabled_int)) = row {
        let has_key = secret_id.is_some();
        let api_key = match secret_id {
            Some(ref sid) => decrypt_secret_for_org(conn, org_id, sid, keyring).unwrap_or_default(),
            None => String::new(),
        };
        return Ok((
            AiProviderConfig {
                provider,
                model,
                base_url,
                api_key,
                timeout_seconds: settings.ai_timeout_seconds,
                enabled: enabled_int != 0,
            },
            has_key,
            "database",
        ));
    }

    let has_env_key = !settings.ai_api_key.trim().is_empty();
    Ok((
        AiProviderConfig {
            provider: settings.ai_provider.clone(),
            model: settings.ai_model.clone(),
            base_url: settings.ai_base_url.clone(),
            api_key: settings.ai_api_key.clone(),
            timeout_seconds: settings.ai_timeout_seconds,
            enabled: settings.ai_provider != "none",
        },
        has_env_key,
        "environment",
    ))
}

pub fn get_ai_status(
    conn: &Connection,
    org_id: &str,
    settings: &Settings,
    keyring: &KeyRing,
) -> Result<AiStatusResponse, String> {
    let (cfg, has_key, source) = load_effective_ai_config(conn, org_id, settings, keyring)?;
    let configured = cfg.is_active();
    Ok(AiStatusResponse {
        configured,
        source: source.to_string(),
        provider: cfg.provider,
        model: cfg.model,
        base_url: cfg.base_url,
        has_api_key: has_key,
        enabled: cfg.enabled,
        assistive_only: true,
        local_model_supported: true,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn save_ai_config(
    conn: &Connection,
    scope: &TenantScope,
    keyring: &KeyRing,
    actor: &str,
    provider: &str,
    model: &str,
    base_url: &str,
    api_key: Option<&str>,
    enabled: bool,
) -> Result<(), String> {
    let clean_provider = provider.trim().to_ascii_lowercase();
    if !matches!(
        clean_provider.as_str(),
        "none" | "openai" | "anthropic" | "ollama"
    ) {
        return Err(format!("Unsupported AI provider '{provider}'"));
    }

    let existing_secret: Option<String> = conn
        .query_row(
            "SELECT api_key_secret_id FROM ai_provider_configs WHERE org_id = ?1",
            params![&scope.org_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed checking existing AI secret: {e}"))?
        .flatten();

    let next_secret_id = if let Some(raw_key) = api_key {
        let trimmed = raw_key.trim();
        if !trimmed.is_empty() {
            let (sid, _) = store_encrypted_secret(conn, scope, keyring, trimmed)?;
            Some(sid)
        } else {
            existing_secret
        }
    } else {
        existing_secret
    };

    let now = now_iso();
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO ai_provider_configs (id, org_id, provider, model, base_url, api_key_secret_id, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(org_id) DO UPDATE SET
           provider = excluded.provider,
           model = excluded.model,
           base_url = excluded.base_url,
           api_key_secret_id = excluded.api_key_secret_id,
           enabled = excluded.enabled,
           updated_at = excluded.updated_at",
        params![
            &id,
            &scope.org_id,
            &clean_provider,
            model.trim(),
            base_url.trim(),
            &next_secret_id,
            if enabled { 1i64 } else { 0i64 },
            &now,
            &now
        ],
    )
    .map_err(|e| format!("Failed saving AI config: {e}"))?;

    append_audit_event(
        conn,
        &scope.org_id,
        Some(&scope.entity_id),
        actor,
        "ai.config.update",
        &scope.org_id,
        json!({"provider": clean_provider, "model": model.trim(), "enabled": enabled}),
    )?;
    Ok(())
}

fn parse_citations_dto(raw: Option<String>) -> Vec<CitationDto> {
    let val: Value = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!([]));
    val.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let source = item.get("source")?.as_str()?.to_string();
            let clause = item.get("clause")?.as_str()?.to_string();
            let excerpt = item
                .get("excerpt")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Some(CitationDto {
                source,
                clause,
                excerpt,
            })
        })
        .collect()
}

#[derive(Debug)]
struct FindingExplainRow {
    control_id: String,
    framework: String,
    control_title: String,
    severity: String,
    resource_id: String,
    status: String,
    reason: String,
    remediation: String,
}

pub async fn explain_finding(
    db: &Database,
    scope: &TenantScope,
    settings: &Settings,
    keyring: &KeyRing,
    finding_id: &str,
) -> Result<ExplainFindingResponse, String> {
    let (f_row, citations, chunks, cfg) = {
        let conn = db.lock();
        let row: Option<FindingExplainRow> = conn
            .query_row(
                "SELECT control_id, framework, control_title, severity, resource_id, status, reason, remediation
                 FROM findings WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                params![finding_id, &scope.org_id, &scope.entity_id],
                |r| {
                    Ok(FindingExplainRow {
                        control_id: r.get(0)?,
                        framework: r.get(1)?,
                        control_title: r.get(2)?,
                        severity: r.get(3)?,
                        resource_id: r.get(4)?,
                        status: r.get(5)?,
                        reason: r.get(6)?,
                        remediation: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|e| format!("Failed reading finding: {e}"))?;

        let f_row = row.ok_or_else(|| format!("Finding '{finding_id}' not found"))?;

        let citations_raw: Option<String> = conn
            .query_row(
                "SELECT citations FROM controls WHERE framework = ?1 AND control_id = ?2 LIMIT 1",
                params![&f_row.framework, &f_row.control_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Failed loading control citations: {e}"))?;
        let citations = parse_citations_dto(citations_raw);
        let chunks = search_framework_chunks(
            &conn,
            &format!(
                "{} {} {}",
                f_row.control_id, f_row.control_title, f_row.reason
            ),
            Some(&f_row.framework),
            3,
        )?;
        let (cfg, _, _) = load_effective_ai_config(&conn, &scope.org_id, settings, keyring)?;
        (f_row, citations, chunks, cfg)
    };
    let control_id = f_row.control_id;
    let framework = f_row.framework;
    let control_title = f_row.control_title;
    let severity = f_row.severity;
    let resource_id = f_row.resource_id;
    let status = f_row.status;
    let reason = f_row.reason;
    let remediation = f_row.remediation;

    let raw_prompt = format!(
        "Framework: {framework}\nControl: {control_id} - {control_title}\nSeverity: {severity}\nResource: {resource_id}\nStatus: {status}\nObserved reason: {reason}\nRecommended remediation: {remediation}"
    );
    let pii_res = redact_indian_pii(&raw_prompt);
    let redacted_context = redact_string(&pii_res.redacted_text, &[]);

    let clause_refs: Vec<String> = citations
        .iter()
        .map(|c| format!("{} {}", c.source, c.clause))
        .collect();

    let (explanation, mode) = if cfg.is_active() {
        let system = "You are an assistive compliance explainer for Sampati. Explain the deterministic finding grounded in citations without inventing compliance statuses.";
        match generate_completion(&cfg, system, &redacted_context).await {
            Ok(txt) => (txt, "llm".to_string()),
            Err(_) => (
                build_deterministic_explanation(
                    &framework,
                    &control_id,
                    &control_title,
                    &status,
                    &redacted_context,
                    &remediation,
                    &clause_refs,
                    chunks.len(),
                ),
                "deterministic_fallback".to_string(),
            ),
        }
    } else {
        (
            build_deterministic_explanation(
                &framework,
                &control_id,
                &control_title,
                &status,
                &redacted_context,
                &remediation,
                &clause_refs,
                chunks.len(),
            ),
            "deterministic_fallback".to_string(),
        )
    };

    Ok(ExplainFindingResponse {
        assistive_only: true,
        mode,
        provider: cfg.provider,
        model: if cfg.model.is_empty() {
            None
        } else {
            Some(cfg.model)
        },
        explanation,
        citations,
        pii_redacted_counts: pii_res.counts,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_deterministic_explanation(
    framework: &str,
    control_id: &str,
    title: &str,
    status: &str,
    context: &str,
    remediation: &str,
    clause_refs: &[String],
    chunk_hits: usize,
) -> String {
    let refs = if clause_refs.is_empty() {
        "the configured compliance pack".to_string()
    } else {
        clause_refs.join(", ")
    };
    format!(
        "[{framework} / {control_id}] '{title}' has deterministic status '{status}'. Evidence summary: {context}. Grounded legal/control references: {refs} ({chunk_hits} reference chunks matched). Recommended remediation: {remediation}"
    )
}

pub async fn suggest_mappings(
    db: &Database,
    org_id: &str,
    settings: &Settings,
    keyring: &KeyRing,
    policy_text: &str,
    framework: Option<&str>,
    limit: usize,
) -> Result<SuggestMappingsResponse, String> {
    let redacted = redact_indian_pii(policy_text);
    let clean_text = redact_string(&redacted.redacted_text, &[]);

    let (matches, chunks, cfg): (Vec<RetrievedControlMatch>, Vec<_>, AiProviderConfig) = {
        let conn = db.lock();
        let matches = search_controls(&conn, &clean_text, framework, limit.clamp(1, 20))?;
        let chunks = search_framework_chunks(&conn, &clean_text, framework, 5)?;
        let (cfg, _, _) = load_effective_ai_config(&conn, org_id, settings, keyring)?;
        (matches, chunks, cfg)
    };

    let mut suggestions = Vec::with_capacity(matches.len());
    {
        let conn = db.lock();
        for m in matches {
            let cit_raw: Option<String> = conn
                .query_row(
                    "SELECT citations FROM controls WHERE framework = ?1 AND control_id = ?2 LIMIT 1",
                    params![&m.framework, &m.control_id],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            suggestions.push(MappingSuggestionDto {
                control_id: m.control_id,
                framework: m.framework,
                title: m.title,
                score: (m.score * 100.0).round() / 100.0,
                citations: parse_citations_dto(cit_raw),
                requires_human_confirmation: true,
            });
        }
    }

    let retrieved_clauses: Vec<RetrievedClauseDto> = chunks
        .into_iter()
        .map(|c| RetrievedClauseDto {
            source: c.source,
            clause: c.clause,
            text: c.text,
            score: (c.score * 100.0).round() / 100.0,
        })
        .collect();

    let mut mode = "deterministic_retrieval".to_string();
    let mut note = if suggestions.is_empty() {
        "No matching controls found in the synced control catalog. Human confirmation is always required.".to_string()
    } else {
        format!(
            "Ranked {} control(s) via deterministic retrieval. Top suggestion: {} ({}). Human confirmation is required before adopting any mapping.",
            suggestions.len(),
            suggestions[0].control_id,
            suggestions[0].title
        )
    };

    if cfg.is_active() && !suggestions.is_empty() {
        let candidates_list = suggestions
            .iter()
            .map(|s| format!("- {} ({}): {}", s.control_id, s.framework, s.title))
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!(
            "Redacted policy statement:\n{clean_text}\n\nCandidate controls:\n{candidates_list}\n\nSummarize alignment in 2 sentences."
        );
        if let Ok(txt) = generate_completion(
            &cfg,
            "You are an assistive compliance mapper. Only reference candidate controls listed below.",
            &prompt,
        )
        .await
        {
            note = txt;
            mode = "llm_with_retrieval".to_string();
        }
    }

    Ok(SuggestMappingsResponse {
        assistive_only: true,
        requires_human_confirmation: true,
        mode,
        model: if cfg.model.is_empty() {
            None
        } else {
            Some(cfg.model)
        },
        note,
        suggestions,
        retrieved_clauses,
        pii_redacted_counts: redacted.counts,
    })
}
