use std::collections::HashSet;

use crate::db::compat::Connection;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievedControlMatch {
    pub control_id: String,
    pub framework: String,
    pub title: String,
    pub description: String,
    pub severity: String,
    pub score: f64,
    pub matched_terms: Vec<String>,
    pub citation_clauses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievedChunk {
    pub framework: String,
    pub source: String,
    pub clause: String,
    pub text: String,
    pub score: f64,
}

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "must", "shall", "should", "have",
    "has", "been", "are", "was", "were", "all", "any", "not", "per", "via", "can",
];

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .map(|w| {
            w.trim_matches(|c: char| c == '-' || c == '_')
                .to_ascii_lowercase()
        })
        .filter(|w| w.len() >= 2 && !STOPWORDS.contains(&w.as_str()))
        .collect()
}

fn expand_synonym(tok: &str) -> Vec<&'static str> {
    match tok {
        "mfa" | "totp" | "2fa" | "authentication" => {
            vec!["mfa", "totp", "authentication", "identity"]
        }
        "bucket" | "buckets" | "storage" | "s3" => {
            vec!["storage", "bucket", "encryption", "public"]
        }
        "audit" | "log" | "logs" | "logging" => vec!["audit", "logging", "retention", "immutable"],
        "incident" | "policy" | "manual" | "governance" | "annual" => {
            vec!["incident", "policy", "manual", "review", "response"]
        }
        _ => vec![],
    }
}

pub fn search_controls(
    conn: &Connection,
    query: &str,
    framework_filter: Option<&str>,
    limit: usize,
) -> Result<Vec<RetrievedControlMatch>, String> {
    let raw_tokens = tokenize(query);
    let mut query_terms: HashSet<String> = raw_tokens.iter().cloned().collect();
    for tok in &raw_tokens {
        for syn in expand_synonym(tok) {
            query_terms.insert(syn.to_string());
        }
    }
    if query_terms.is_empty() {
        return Ok(vec![]);
    }

    let mut stmt = conn
        .prepare(
            "SELECT control_id, framework, title, description, category, severity, citations, remediation
             FROM controls ORDER BY framework, control_id",
        )
        .map_err(|e| format!("Failed querying controls for retrieval: {e}"))?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })
        .map_err(|e| format!("Failed mapping controls retrieval rows: {e}"))?;

    let mut scored = Vec::new();
    for item in rows {
        let (
            control_id,
            framework,
            title,
            description,
            category,
            severity,
            citations_str,
            remediation,
        ) = item.map_err(|e| format!("Control retrieval decode error: {e}"))?;
        if let Some(fw) = framework_filter
            && !fw.trim().is_empty()
            && framework != fw
        {
            continue;
        }

        let citations_val: serde_json::Value =
            serde_json::from_str(&citations_str).unwrap_or_else(|_| serde_json::json!([]));
        let citation_clauses: Vec<String> = citations_val
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let s = c.get("source").and_then(|v| v.as_str()).unwrap_or("");
                let cl = c.get("clause").and_then(|v| v.as_str()).unwrap_or("");
                if s.is_empty() && cl.is_empty() {
                    None
                } else {
                    Some(format!("{s} ({cl})"))
                }
            })
            .collect();

        let title_tokens: HashSet<String> = tokenize(&title).into_iter().collect();
        let body_text = format!(
            "{control_id} {title} {description} {category} {remediation} {}",
            citation_clauses.join(" ")
        );
        let body_tokens: Vec<String> = tokenize(&body_text);
        let body_set: HashSet<String> = body_tokens.iter().cloned().collect();

        let mut score = 0.0f64;
        let mut matched = Vec::new();
        for qt in &query_terms {
            if body_set.contains(qt) {
                let is_exact_user_term = raw_tokens.contains(qt);
                let base = if is_exact_user_term { 2.0 } else { 0.8 };
                let title_boost = if title_tokens.contains(qt) { 1.5 } else { 0.0 };
                let tf = body_tokens.iter().filter(|t| *t == qt).count() as f64;
                score += base + title_boost + (tf.ln_1p() * 0.5);
                matched.push(qt.clone());
            }
        }
        matched.sort();
        if score > 0.0 {
            scored.push(RetrievedControlMatch {
                control_id,
                framework,
                title,
                description,
                severity,
                score,
                matched_terms: matched,
                citation_clauses,
            });
        }
    }

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.control_id.cmp(&b.control_id))
    });
    scored.truncate(limit.clamp(1, 25));
    Ok(scored)
}

pub fn search_framework_chunks(
    conn: &Connection,
    query: &str,
    framework_filter: Option<&str>,
    limit: usize,
) -> Result<Vec<RetrievedChunk>, String> {
    let query_terms: HashSet<String> = tokenize(query).into_iter().collect();
    if query_terms.is_empty() {
        return Ok(vec![]);
    }

    let mut stmt = conn
        .prepare("SELECT framework, source, clause, text FROM framework_chunks")
        .map_err(|e| format!("Failed querying framework chunks: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| format!("Failed mapping framework chunks: {e}"))?;

    let mut out = Vec::new();
    for item in rows {
        let (framework, source, clause, text) =
            item.map_err(|e| format!("Framework chunk row error: {e}"))?;
        if let Some(fw) = framework_filter
            && !fw.trim().is_empty()
            && framework != fw
        {
            continue;
        }
        let chunk_tokens = tokenize(&format!("{source} {clause} {text}"));
        let chunk_set: HashSet<String> = chunk_tokens.iter().cloned().collect();
        let score: f64 = query_terms
            .iter()
            .filter(|t| chunk_set.contains(*t))
            .map(|t| 1.0 + (chunk_tokens.iter().filter(|x| *x == t).count() as f64).ln_1p())
            .sum();
        if score > 0.0 {
            out.push(RetrievedChunk {
                framework,
                source,
                clause,
                text,
                score,
            });
        }
    }

    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(limit.clamp(1, 20));
    Ok(out)
}
