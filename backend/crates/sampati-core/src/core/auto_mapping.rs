// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plugin auto-mapping: a plugin that brings a list of controls maps to the
//! common control catalogue automatically, with no manual configuration.
//!
//! Rules, in order (see `docs/common-controls.md`):
//!
//! 1. **Exact ID** — a declared `common_control_id`, a
//!    `provides_common_controls` entry, a `mapping_file` entry, or an
//!    incoming `control_id` equal to a catalogue ID (legacy `CC-01`…`CC-28`
//!    aliases resolve first): mapping created as `equivalent`. This is the
//!    plugin author's explicit assertion, the same trust as a hand-written
//!    mapping file, and still labelled `review_status: draft`.
//! 2. **Exact ID not in the catalogue** — the control is added to the
//!    catalogue under that ID, `status: draft`, with the plugin recorded
//!    as its source, then mapped as in rule 1.
//! 3. **Strong text match** (identical normalised titles, or score >=
//!    [`STRONG_THRESHOLD`] with a clear margin over the runner-up): a draft
//!    `related` mapping plus a pending review-queue entry. `related`
//!    mappings never inherit a pass, so a machine guess can never produce
//!    a false pass; only a human approving the queue entry upgrades it to
//!    `equivalent`.
//! 4. **Weak or ambiguous match**: review queue only, no mapping row. The
//!    requirement keeps direct evaluation exactly as before.
//! 5. **Unique control** (no candidate at or above [`WEAK_THRESHOLD`]):
//!    added to the catalogue automatically under a new `PREFIX-NN` ID with
//!    the plugin as source, and mapped to itself. A later plugin bringing
//!    the same control finds it here and reuses it instead of duplicating.
//!
//! Every auto-created definition is `status: draft` and every auto mapping
//! `review_status: draft` until human review; nothing here claims expert
//! review. Re-running for the same plugin is idempotent and never
//! resurrects a rejected suggestion.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::contracts::{MappingType, RuleEngine, RuleSpec, is_common_control_id};
use crate::core::common_controls::{load_from_db, resolve_legacy_alias, sync_bundle};
use crate::core::plugin_loader::PluginRegistry;
use crate::db::now_iso;

/// Score at or above which a text match is "strong" (draft + review).
pub const STRONG_THRESHOLD: f64 = 0.80;
/// Score at or above which a text match is at least worth human review.
/// Below this, the control is treated as unique and joins the catalogue.
pub const WEAK_THRESHOLD: f64 = 0.35;
/// Required lead over the runner-up candidate; closer than this is
/// ambiguous and goes to the review queue even at a high score.
pub const AMBIGUITY_MARGIN: f64 = 0.15;

/// The eight packs bundled with CE. Their rows already carry curated draft
/// mappings (985 of 986); the one unmapped row is not a control
/// obligation, not a new plugin bringing controls, so auto-mapping does not
/// invent catalogue entries for them. Every other plugin — compliance
/// pack rows included — auto-maps.
pub const BUNDLED_PACK_IDS: &[&str] = &[
    "in.dpdp",
    "in.cert-in",
    "iso27001",
    "nist-csf",
    "cis-v8",
    "eu.gdpr",
    "au.essential-eight",
    "in.it-act-spdi",
];

/// One control a plugin brings, normalised across the three input shapes
/// (pack controls, `provides_controls`, exact-ID declarations).
#[derive(Debug, Clone, PartialEq)]
pub struct IncomingControl {
    pub plugin_id: String,
    pub pack: String,
    pub framework: String,
    pub framework_version: String,
    pub control_id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub keywords: Vec<String>,
    pub evidence_types: Vec<String>,
    /// Exact catalogue ID asserted by the plugin author, if any.
    pub declared_common_control_id: Option<String>,
    /// Mapping type asserted by a pack `mapping_file`, if any. Defaults to
    /// `equivalent` for exact-ID declarations.
    pub declared_mapping_type: Option<MappingType>,
}

/// A scored catalogue candidate for an incoming control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchCandidate {
    pub common_control_id: String,
    pub title: String,
    pub score: f64,
}

/// What auto-mapping did, for sync/install responses and tests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoMappingSummary {
    /// Exact-ID mappings created or already present.
    pub exact_mapped: usize,
    /// Strong text matches stored as draft `related` mappings awaiting
    /// review (never auto-pass).
    pub strong_draft: usize,
    /// Weak/ambiguous matches waiting in the review queue with no mapping.
    pub queued_for_review: usize,
    /// Unique controls added to the catalogue with their source plugin.
    pub catalogue_added: usize,
    /// Incoming controls that reused a catalogue entry an earlier plugin
    /// (or the bundle) already provided, instead of duplicating it.
    pub reused: usize,
    /// Already decided (approved/rejected/created) or already mapped;
    /// re-runs change nothing for these.
    pub unchanged: usize,
}

/// A pending (or resolved) review-queue entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewQueueEntry {
    pub id: String,
    pub plugin_id: String,
    pub pack: String,
    pub framework: String,
    pub framework_version: String,
    pub control_id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub keywords: Vec<String>,
    pub evidence_types: Vec<String>,
    pub declared_common_control_id: Option<String>,
    pub candidates: Vec<MatchCandidate>,
    pub best_score: f64,
    /// `strong_match`, `weak_match` or `ambiguous_match`.
    pub reason: String,
    /// `pending`, `approved`, `rejected` or `created_unique`.
    pub status: String,
    pub resolved_common_control_id: Option<String>,
    pub resolved_by: Option<String>,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

const STOPWORDS: &[&str] = &[
    "the", "a", "an", "of", "for", "and", "or", "to", "in", "on", "with", "by", "is", "are", "be",
    "must", "should", "all", "any", "per", "via",
];

fn stem(token: &str) -> &str {
    for suffix in ["ing", "ed", "es", "s"] {
        if token.len() > suffix.len() + 3
            && let Some(stripped) = token.strip_suffix(suffix)
        {
            return stripped;
        }
    }
    token
}

/// Normalised token set for matching: lowercase, split on
/// non-alphanumerics, stopwords dropped, light stemming.
pub fn normalize_tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 1 && !STOPWORDS.contains(t))
        .map(|t| stem(t).to_string())
        .collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let intersection = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    intersection / union
}

struct CatalogueEntry {
    id: String,
    title: String,
    category: String,
    title_tokens: HashSet<String>,
    all_tokens: HashSet<String>,
    source_bundle: String,
}

fn load_catalogue(conn: &Connection) -> Result<Vec<CatalogueEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, title, category, description, source_bundle FROM common_controls")
        .map_err(|e| format!("Failed preparing catalogue query: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| format!("Failed querying catalogue: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting catalogue: {e}"))?;
    Ok(rows
        .into_iter()
        .map(|(id, title, category, description, source_bundle)| {
            let title_tokens = normalize_tokens(&title);
            let mut all_tokens = title_tokens.clone();
            all_tokens.extend(normalize_tokens(&description));
            all_tokens.extend(normalize_tokens(&category));
            CatalogueEntry {
                id,
                title,
                category,
                title_tokens,
                all_tokens,
                source_bundle,
            }
        })
        .collect())
}

/// Score one incoming control against one catalogue entry. Title tokens
/// dominate; keyword hits and a shared category are supporting evidence,
/// never enough on their own to reach the strong threshold.
pub fn match_score(
    incoming: &IncomingControl,
    catalogue_title: &str,
    catalogue_category: &str,
    catalogue_description: &str,
) -> f64 {
    let entry = CatalogueEntry {
        id: String::new(),
        title: catalogue_title.to_string(),
        category: catalogue_category.to_string(),
        title_tokens: normalize_tokens(catalogue_title),
        all_tokens: {
            let mut tokens = normalize_tokens(catalogue_title);
            tokens.extend(normalize_tokens(catalogue_description));
            tokens.extend(normalize_tokens(catalogue_category));
            tokens
        },
        source_bundle: String::new(),
    };
    score_against(incoming, &entry)
}

fn score_against(incoming: &IncomingControl, entry: &CatalogueEntry) -> f64 {
    let incoming_title = normalize_tokens(&incoming.title);
    if !incoming_title.is_empty() && incoming_title == entry.title_tokens {
        return 1.0;
    }
    let title_score = jaccard(&incoming_title, &entry.title_tokens);
    let mut incoming_all = incoming_title.clone();
    incoming_all.extend(normalize_tokens(&incoming.description));
    for keyword in &incoming.keywords {
        incoming_all.extend(normalize_tokens(keyword));
    }
    let all_score = jaccard(&incoming_all, &entry.all_tokens);
    let mut score = 0.75 * title_score + 0.25 * all_score;
    // Exact keyword phrases present in the catalogue title are a real
    // signal, but capped so keywords alone cannot force a strong match.
    let keyword_hits = incoming
        .keywords
        .iter()
        .filter(|k| {
            let tokens = normalize_tokens(k);
            !tokens.is_empty() && tokens.iter().all(|t| entry.title_tokens.contains(t))
        })
        .count();
    score += (keyword_hits as f64 * 0.05).min(0.10);
    if !incoming.category.is_empty() && incoming.category == entry.category {
        score += 0.05;
    }
    score.min(1.0)
}

fn ranked_candidates(
    incoming: &IncomingControl,
    catalogue: &[CatalogueEntry],
) -> Vec<MatchCandidate> {
    let mut candidates: Vec<MatchCandidate> = catalogue
        .iter()
        .map(|entry| MatchCandidate {
            common_control_id: entry.id.clone(),
            title: entry.title.clone(),
            score: (score_against(incoming, entry) * 1000.0).round() / 1000.0,
        })
        .filter(|c| c.score >= WEAK_THRESHOLD)
        .collect();
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.common_control_id.cmp(&b.common_control_id))
    });
    candidates.truncate(5);
    candidates
}

fn category_prefix(category: &str) -> &'static str {
    match category {
        "application-sdlc" | "application" => "APP",
        "assets" | "asset-management" => "AST",
        "data-protection" | "data" => "DAT",
        "endpoint-platform" | "endpoint" => "END",
        "governance" => "GOV",
        "identity-access" | "identity" | "access-control" => "IAM",
        "incident" | "incident-response" => "INC",
        "logging-monitoring" | "logging" | "monitoring" => "LOG",
        "network" => "NET",
        "physical" => "PHY",
        "people" | "hr" => "PPL",
        "privacy" => "PRI",
        "resilience" | "backup" | "continuity" => "RES",
        "risk" => "RSK",
        "sector" => "SEC",
        "vendor" | "third-party" => "VEN",
        _ => "GEN",
    }
}

fn next_catalogue_id(conn: &Connection, category: &str) -> Result<String, String> {
    let prefix = category_prefix(category);
    let mut stmt = conn
        .prepare("SELECT id FROM common_controls WHERE id LIKE ?1")
        .map_err(|e| format!("Failed preparing catalogue id query: {e}"))?;
    let ids = stmt
        .query_map(params![format!("{prefix}-%")], |r| r.get::<_, String>(0))
        .map_err(|e| format!("Failed querying catalogue ids: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting catalogue ids: {e}"))?;
    let max_number = ids
        .iter()
        .filter_map(|id| id.rsplit('-').next()?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    Ok(format!("{prefix}-{:02}", max_number + 1))
}

/// Insert a draft catalogue definition brought by a plugin. Returns false
/// when the ID already exists (the caller then reuses the existing entry).
fn add_to_catalogue(
    conn: &Connection,
    id: &str,
    incoming: &IncomingControl,
) -> Result<bool, String> {
    let now = now_iso();
    let test = RuleSpec {
        engine: RuleEngine::Manual,
        quantifier: "all".to_string(),
        all_of: vec![],
        any_of: vec![],
        none_of: vec![],
        check_function: None,
        params: Default::default(),
    };
    let manual_evidence = serde_json::json!({
        "guidance": format!(
            "Upload evidence showing: {}. This control was added to the catalogue automatically from plugin '{}' and is draft pending review.",
            incoming.title, incoming.plugin_id
        ),
        "accepted_types": ["pdf", "png", "docx"],
    });
    let description = if incoming.description.trim().is_empty() {
        format!(
            "Draft common control added automatically from plugin '{}': {}. Expert review is pending.",
            incoming.plugin_id, incoming.title
        )
    } else {
        incoming.description.clone()
    };
    let category = if incoming.category.trim().is_empty() {
        "general".to_string()
    } else {
        incoming.category.clone()
    };
    let inserted = conn
        .execute(
            "INSERT OR IGNORE INTO common_controls (id, title, category, description, evidence_types, test, manual_evidence, owner_role_hint, review_interval_days, version, status, source_bundle, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'admin', 365, 1, 'draft', ?8, ?9, ?9)",
            params![
                id,
                &incoming.title,
                &category,
                &description,
                serde_json::to_string(&incoming.evidence_types).unwrap_or_else(|_| "[]".to_string()),
                serde_json::to_string(&test).unwrap_or_else(|_| "{}".to_string()),
                manual_evidence.to_string(),
                format!("plugin:{}", incoming.plugin_id),
                &now,
            ],
        )
        .map_err(|e| format!("Failed adding common control '{id}' to catalogue: {e}"))?;
    Ok(inserted > 0)
}

fn record_source(
    conn: &Connection,
    common_control_id: &str,
    incoming: &IncomingControl,
) -> Result<(), String> {
    let now = now_iso();
    conn.execute(
        "INSERT INTO common_control_plugin_sources (common_control_id, plugin_id, source_control_id, first_seen_at, last_seen_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(common_control_id, plugin_id, source_control_id)
         DO UPDATE SET last_seen_at = excluded.last_seen_at",
        params![
            common_control_id,
            &incoming.plugin_id,
            &incoming.control_id,
            &now
        ],
    )
    .map_err(|e| format!("Failed recording plugin source for '{common_control_id}': {e}"))?;
    Ok(())
}

/// Create a mapping unless one already exists for this requirement and
/// common control. An existing mapping (bundled, approved, or from an
/// earlier run) is never overwritten by auto-mapping. Returns true when a
/// new mapping was created.
fn ensure_mapping(
    conn: &Connection,
    incoming: &IncomingControl,
    common_control_id: &str,
    mapping_type: MappingType,
    confidence: &str,
    source: &str,
) -> Result<bool, String> {
    let now = now_iso();
    let inserted = conn
        .execute(
            "INSERT OR IGNORE INTO control_mappings (id, pack, framework, framework_version, control_id, common_control_id, mapping_type, delta, confidence, review_status, source, source_bundle, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, 'draft', ?9, ?10, ?11, ?11)",
            params![
                Uuid::new_v4().to_string(),
                &incoming.pack,
                &incoming.framework,
                &incoming.framework_version,
                &incoming.control_id,
                common_control_id,
                mapping_type.as_str(),
                confidence,
                source,
                format!("plugin:{}", incoming.plugin_id),
                &now,
            ],
        )
        .map_err(|e| {
            format!(
                "Failed auto-mapping {} -> {common_control_id}: {e}",
                incoming.control_id
            )
        })?;
    Ok(inserted > 0)
}

fn existing_mapping_type(
    conn: &Connection,
    incoming: &IncomingControl,
    common_control_id: &str,
) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT mapping_type FROM control_mappings
         WHERE framework = ?1 AND framework_version = ?2 AND control_id = ?3 AND common_control_id = ?4",
        params![
            &incoming.framework,
            &incoming.framework_version,
            &incoming.control_id,
            common_control_id
        ],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed checking existing mapping: {e}"))
}

fn queue_status(conn: &Connection, incoming: &IncomingControl) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT status FROM common_control_review_queue
         WHERE plugin_id = ?1 AND framework = ?2 AND framework_version = ?3 AND control_id = ?4",
        params![
            &incoming.plugin_id,
            &incoming.framework,
            &incoming.framework_version,
            &incoming.control_id
        ],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed checking review queue: {e}"))
}

fn enqueue(
    conn: &Connection,
    incoming: &IncomingControl,
    candidates: &[MatchCandidate],
    reason: &str,
) -> Result<(), String> {
    let now = now_iso();
    let best_score = candidates.first().map(|c| c.score).unwrap_or(0.0);
    conn.execute(
        "INSERT INTO common_control_review_queue (id, plugin_id, pack, framework, framework_version, control_id, title, description, category, keywords, evidence_types, declared_common_control_id, candidates, best_score, reason, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'pending', ?16, ?16)
         ON CONFLICT(plugin_id, framework, framework_version, control_id) DO UPDATE SET
           title = excluded.title, description = excluded.description,
           category = excluded.category, keywords = excluded.keywords,
           evidence_types = excluded.evidence_types,
           declared_common_control_id = excluded.declared_common_control_id,
           candidates = excluded.candidates, best_score = excluded.best_score,
           reason = excluded.reason, updated_at = excluded.updated_at
         WHERE common_control_review_queue.status = 'pending'",
        params![
            Uuid::new_v4().to_string(),
            &incoming.plugin_id,
            &incoming.pack,
            &incoming.framework,
            &incoming.framework_version,
            &incoming.control_id,
            &incoming.title,
            &incoming.description,
            &incoming.category,
            serde_json::to_string(&incoming.keywords).unwrap_or_else(|_| "[]".to_string()),
            serde_json::to_string(&incoming.evidence_types).unwrap_or_else(|_| "[]".to_string()),
            &incoming.declared_common_control_id,
            serde_json::to_string(candidates).unwrap_or_else(|_| "[]".to_string()),
            best_score,
            reason,
            &now,
        ],
    )
    .map_err(|e| format!("Failed queueing {} for review: {e}", incoming.control_id))?;
    Ok(())
}

/// Auto-map a batch of incoming controls from one or more plugins. The
/// bundled catalogue is synced first so matching always sees it; plugin
/// additions from earlier runs are preserved (bundle sync only prunes its
/// own rows) and are what later plugins reuse.
pub fn auto_map_controls(
    conn: &Connection,
    incoming_controls: &[IncomingControl],
) -> Result<AutoMappingSummary, String> {
    sync_bundle(conn)?;
    let mut summary = AutoMappingSummary::default();
    // Catalogue is reloaded after every addition so a control added by an
    // earlier entry in the same batch is reused by later entries.
    let mut catalogue = load_catalogue(conn)?;
    let mut catalogue_ids: HashSet<String> = catalogue.iter().map(|e| e.id.clone()).collect();
    let mut plugin_sourced: HashSet<String> = catalogue
        .iter()
        .filter(|e| e.source_bundle.starts_with("plugin:"))
        .map(|e| e.id.clone())
        .collect();

    for incoming in incoming_controls {
        // A decided queue entry (approved / rejected / created unique) is
        // final for this plugin control; re-runs must not undo a human.
        if let Some(status) = queue_status(conn, incoming)?
            && status != "pending"
        {
            summary.unchanged += 1;
            continue;
        }

        // Rules 1-2: exact ID asserted by the author, or the incoming
        // control_id itself is a catalogue ID.
        let exact_id = incoming
            .declared_common_control_id
            .clone()
            .filter(|id| is_common_control_id(id))
            .or_else(|| {
                if is_common_control_id(&incoming.control_id) {
                    Some(incoming.control_id.clone())
                } else {
                    None
                }
            })
            .map(|id| resolve_legacy_alias(&id).unwrap_or(id));
        if let Some(cc_id) = exact_id {
            if !catalogue_ids.contains(&cc_id) {
                // Rule 2: new control joins the catalogue under its ID.
                if add_to_catalogue(conn, &cc_id, incoming)? {
                    summary.catalogue_added += 1;
                    plugin_sourced.insert(cc_id.clone());
                }
                catalogue = load_catalogue(conn)?;
                catalogue_ids = catalogue.iter().map(|e| e.id.clone()).collect();
            } else if plugin_sourced.contains(&cc_id) {
                summary.reused += 1;
            }
            let mapping_type = incoming
                .declared_mapping_type
                .unwrap_or(MappingType::Equivalent);
            ensure_mapping(
                conn,
                incoming,
                &cc_id,
                mapping_type,
                "high",
                &format!("auto-mapping:exact-id:{}", incoming.plugin_id),
            )?;
            record_source(conn, &cc_id, incoming)?;
            summary.exact_mapped += 1;
            continue;
        }

        // A requirement that already has a mapping (curated bundle mapping,
        // approved review, or an earlier auto-mapping run) is left alone:
        // text matching must never pile a second guess onto a decided row.
        let already_mapped: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM control_mappings
                 WHERE framework = ?1 AND framework_version = ?2 AND control_id = ?3)",
                params![
                    &incoming.framework,
                    &incoming.framework_version,
                    &incoming.control_id
                ],
                |r| r.get(0),
            )
            .map_err(|e| format!("Failed checking existing mappings: {e}"))?;
        if already_mapped {
            summary.unchanged += 1;
            continue;
        }

        let candidates = ranked_candidates(incoming, &catalogue);
        let best = candidates.first();
        let runner_up = candidates.get(1).map(|c| c.score).unwrap_or(0.0);
        match best {
            None => {
                // Rule 5: unique control joins the catalogue.
                let cc_id = next_catalogue_id(conn, &incoming.category)?;
                if add_to_catalogue(conn, &cc_id, incoming)? {
                    summary.catalogue_added += 1;
                    plugin_sourced.insert(cc_id.clone());
                }
                ensure_mapping(
                    conn,
                    incoming,
                    &cc_id,
                    MappingType::Equivalent,
                    "high",
                    &format!("auto-mapping:unique:{}", incoming.plugin_id),
                )?;
                record_source(conn, &cc_id, incoming)?;
                catalogue = load_catalogue(conn)?;
                catalogue_ids = catalogue.iter().map(|e| e.id.clone()).collect();
            }
            Some(best)
                if best.score >= STRONG_THRESHOLD && best.score - runner_up >= AMBIGUITY_MARGIN =>
            {
                // Rule 3: strong text match. Draft `related` mapping only —
                // never auto-pass — plus a review-queue entry. If a mapping
                // to this candidate already exists (bundled or approved),
                // leave it and the queue alone.
                if existing_mapping_type(conn, incoming, &best.common_control_id)?.is_some() {
                    summary.unchanged += 1;
                    continue;
                }
                ensure_mapping(
                    conn,
                    incoming,
                    &best.common_control_id,
                    MappingType::Related,
                    "medium",
                    &format!("auto-mapping:strong:{}", incoming.plugin_id),
                )?;
                enqueue(conn, incoming, &candidates, "strong_match")?;
                if plugin_sourced.contains(&best.common_control_id) {
                    summary.reused += 1;
                }
                summary.strong_draft += 1;
            }
            Some(best) => {
                // Rule 4: weak or ambiguous. Queue only, no mapping row,
                // and no catalogue addition (a near-duplicate would poison
                // future matching); the reviewer decides.
                let reason = if best.score >= STRONG_THRESHOLD {
                    "ambiguous_match"
                } else {
                    "weak_match"
                };
                enqueue(conn, incoming, &candidates, reason)?;
                summary.queued_for_review += 1;
            }
        }
    }
    Ok(summary)
}

/// Collect every incoming control from the loaded registry: compliance
/// pack rows (with `mapping_file` declarations applied), declared
/// `provides_controls`, and `provides_common_controls` exact IDs.
/// Disabled plugins are skipped by the caller via `disabled`.
pub fn incoming_from_registry(
    registry: &PluginRegistry,
    disabled: &HashSet<String>,
) -> Vec<IncomingControl> {
    let mut incoming = Vec::new();
    let mut compliance: Vec<_> = registry.compliance_plugins.values().collect();
    compliance.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    for plugin in compliance {
        if disabled.contains(&plugin.manifest.id) {
            continue;
        }
        if BUNDLED_PACK_IDS.contains(&plugin.manifest.id.as_str())
            && plugin.declared_mappings.is_empty()
            && plugin.manifest.provides_controls.is_empty()
            && plugin.manifest.provides_common_controls.is_empty()
        {
            // Bundled pack with no new declarations: curated mappings
            // already cover what they cover (see BUNDLED_PACK_IDS).
            continue;
        }
        let declared: HashMap<&str, &crate::core::plugin_loader::DeclaredMapping> = plugin
            .declared_mappings
            .iter()
            .map(|m| (m.control_id.as_str(), m))
            .collect();
        for control in &plugin.controls {
            let mapping = declared.get(control.control_id.as_str());
            incoming.push(IncomingControl {
                plugin_id: plugin.manifest.id.clone(),
                pack: plugin.manifest.id.clone(),
                framework: control.framework.clone(),
                framework_version: control.framework_version.clone(),
                control_id: control.control_id.clone(),
                title: control.title.clone(),
                description: control.description.clone(),
                category: control.category.clone(),
                keywords: vec![],
                evidence_types: control.requires.clone(),
                declared_common_control_id: mapping.map(|m| m.common_control_id.clone()),
                declared_mapping_type: mapping.map(|m| m.mapping_type),
            });
        }
        push_declared(&mut incoming, &plugin.manifest);
    }
    let mut platform: Vec<_> = registry.platform_plugins.values().collect();
    platform.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    for plugin in platform {
        if disabled.contains(&plugin.manifest.id) {
            continue;
        }
        push_declared(&mut incoming, &plugin.manifest);
    }
    incoming
}

fn push_declared(incoming: &mut Vec<IncomingControl>, manifest: &crate::contracts::PluginManifest) {
    for control in &manifest.provides_controls {
        incoming.push(IncomingControl {
            plugin_id: manifest.id.clone(),
            pack: manifest.id.clone(),
            framework: format!("plugin:{}", manifest.id),
            framework_version: manifest.version.clone(),
            control_id: control.id.clone(),
            title: control.title.clone(),
            description: control.description.clone(),
            category: control.category.clone(),
            keywords: control.keywords.clone(),
            evidence_types: control.evidence_types.clone(),
            declared_common_control_id: control.common_control_id.clone(),
            declared_mapping_type: None,
        });
    }
    for cc_id in &manifest.provides_common_controls {
        // Skip IDs already declared with a title via provides_controls.
        if manifest
            .provides_controls
            .iter()
            .any(|c| c.common_control_id.as_deref() == Some(cc_id.as_str()))
        {
            continue;
        }
        incoming.push(IncomingControl {
            plugin_id: manifest.id.clone(),
            pack: manifest.id.clone(),
            framework: format!("plugin:{}", manifest.id),
            framework_version: manifest.version.clone(),
            control_id: cc_id.clone(),
            title: cc_id.clone(),
            description: String::new(),
            category: String::new(),
            keywords: vec![],
            evidence_types: manifest.provides_evidence_types.clone(),
            declared_common_control_id: Some(cc_id.clone()),
            declared_mapping_type: None,
        });
    }
}

/// Run auto-mapping for every enabled plugin in the registry. Called from
/// plugin reconciliation, so install, sync and startup all map new plugin
/// controls without any manual step.
pub fn run_for_registry(
    conn: &Connection,
    registry: &PluginRegistry,
    disabled: &HashSet<String>,
) -> Result<AutoMappingSummary, String> {
    let incoming = incoming_from_registry(registry, disabled);
    auto_map_controls(conn, &incoming)
}

/// List review-queue entries, optionally filtered by status.
pub fn list_review_queue(
    conn: &Connection,
    status: Option<&str>,
) -> Result<Vec<ReviewQueueEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, plugin_id, pack, framework, framework_version, control_id, title,
                    description, category, keywords, evidence_types,
                    declared_common_control_id, candidates, best_score, reason, status,
                    resolved_common_control_id, resolved_by, resolved_at, created_at, updated_at
             FROM common_control_review_queue
             WHERE (?1 IS NULL OR status = ?1)
             ORDER BY created_at, plugin_id, control_id",
        )
        .map_err(|e| format!("Failed preparing review queue query: {e}"))?;
    let entries = stmt
        .query_map(params![status], |r| {
            Ok(ReviewQueueEntry {
                id: r.get(0)?,
                plugin_id: r.get(1)?,
                pack: r.get(2)?,
                framework: r.get(3)?,
                framework_version: r.get(4)?,
                control_id: r.get(5)?,
                title: r.get(6)?,
                description: r.get(7)?,
                category: r.get(8)?,
                keywords: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
                evidence_types: serde_json::from_str(&r.get::<_, String>(10)?).unwrap_or_default(),
                declared_common_control_id: r.get(11)?,
                candidates: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
                best_score: r.get(13)?,
                reason: r.get(14)?,
                status: r.get(15)?,
                resolved_common_control_id: r.get(16)?,
                resolved_by: r.get(17)?,
                resolved_at: r.get(18)?,
                created_at: r.get(19)?,
                updated_at: r.get(20)?,
            })
        })
        .map_err(|e| format!("Failed querying review queue: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting review queue: {e}"))?;
    Ok(entries)
}

/// Resolve one pending queue entry. `approve` maps the control to the
/// chosen candidate as `equivalent` (an admin decision, recorded as
/// `review_status: reviewed` — not claimed as expert review);
/// `create_unique` adds it to the catalogue and maps it to itself;
/// `reject` drops the suggestion and any draft mapping it created.
pub fn resolve_review_entry(
    conn: &Connection,
    entry_id: &str,
    action: &str,
    common_control_id: Option<&str>,
    resolved_by: &str,
) -> Result<ReviewQueueEntry, String> {
    let entry = list_review_queue(conn, None)?
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| format!("Review queue entry '{entry_id}' not found"))?;
    if entry.status != "pending" {
        return Err(format!(
            "Review queue entry '{entry_id}' is already {}",
            entry.status
        ));
    }
    let incoming = IncomingControl {
        plugin_id: entry.plugin_id.clone(),
        pack: entry.pack.clone(),
        framework: entry.framework.clone(),
        framework_version: entry.framework_version.clone(),
        control_id: entry.control_id.clone(),
        title: entry.title.clone(),
        description: entry.description.clone(),
        category: entry.category.clone(),
        keywords: entry.keywords.clone(),
        evidence_types: entry.evidence_types.clone(),
        declared_common_control_id: entry.declared_common_control_id.clone(),
        declared_mapping_type: None,
    };
    let now = now_iso();
    let (status, resolved_cc): (&str, Option<String>) = match action {
        "approve" => {
            let cc_id = common_control_id
                .map(str::to_string)
                .or_else(|| {
                    entry
                        .candidates
                        .first()
                        .map(|c| c.common_control_id.clone())
                })
                .ok_or_else(|| {
                    "approve needs a common_control_id (the entry has no candidates)".to_string()
                })?;
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM common_controls WHERE id = ?1)",
                    params![&cc_id],
                    |r| r.get(0),
                )
                .map_err(|e| format!("Failed checking common control '{cc_id}': {e}"))?;
            if !exists {
                return Err(format!("Common control '{cc_id}' is not in the catalogue"));
            }
            // Upgrade the draft `related` mapping if one exists, else
            // create the approved mapping directly.
            conn.execute(
                "INSERT INTO control_mappings (id, pack, framework, framework_version, control_id, common_control_id, mapping_type, delta, confidence, review_status, source, source_bundle, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'equivalent', NULL, 'high', 'reviewed', ?7, ?8, ?9, ?9)
                 ON CONFLICT(framework, framework_version, control_id, common_control_id) DO UPDATE SET
                   mapping_type = 'equivalent', confidence = 'high',
                   review_status = 'reviewed', source = excluded.source,
                   updated_at = excluded.updated_at",
                params![
                    Uuid::new_v4().to_string(),
                    &incoming.pack,
                    &incoming.framework,
                    &incoming.framework_version,
                    &incoming.control_id,
                    &cc_id,
                    format!("auto-mapping:approved:{}", incoming.plugin_id),
                    format!("plugin:{}", incoming.plugin_id),
                    &now,
                ],
            )
            .map_err(|e| format!("Failed approving mapping to '{cc_id}': {e}"))?;
            record_source(conn, &cc_id, &incoming)?;
            ("approved", Some(cc_id))
        }
        "create_unique" => {
            let cc_id = next_catalogue_id(conn, &incoming.category)?;
            add_to_catalogue(conn, &cc_id, &incoming)?;
            ensure_mapping(
                conn,
                &incoming,
                &cc_id,
                MappingType::Equivalent,
                "high",
                &format!("auto-mapping:unique:{}", incoming.plugin_id),
            )?;
            record_source(conn, &cc_id, &incoming)?;
            ("created_unique", Some(cc_id))
        }
        "reject" => {
            // Remove only draft mappings this suggestion created; bundled
            // or approved mappings are never touched.
            conn.execute(
                "DELETE FROM control_mappings
                 WHERE framework = ?1 AND framework_version = ?2 AND control_id = ?3
                   AND review_status = 'draft' AND source LIKE 'auto-mapping:%'",
                params![
                    &incoming.framework,
                    &incoming.framework_version,
                    &incoming.control_id
                ],
            )
            .map_err(|e| format!("Failed removing draft auto-mapping: {e}"))?;
            ("rejected", None)
        }
        other => {
            return Err(format!(
                "Unknown action '{other}'; use approve, create_unique or reject"
            ));
        }
    };
    conn.execute(
        "UPDATE common_control_review_queue
         SET status = ?1, resolved_common_control_id = ?2, resolved_by = ?3,
             resolved_at = ?4, updated_at = ?4
         WHERE id = ?5",
        params![status, &resolved_cc, resolved_by, &now, entry_id],
    )
    .map_err(|e| format!("Failed recording review resolution: {e}"))?;
    list_review_queue(conn, None)?
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| format!("Review queue entry '{entry_id}' not found after resolve"))
}

/// Catalogue entries with the plugins that brought or reused them, for
/// provenance display. Returns (common_control_id, plugin_id,
/// source_control_id) rows.
pub fn plugin_sources(conn: &Connection) -> Result<Vec<(String, String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT common_control_id, plugin_id, source_control_id
             FROM common_control_plugin_sources ORDER BY common_control_id, plugin_id",
        )
        .map_err(|e| format!("Failed preparing plugin sources query: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| format!("Failed querying plugin sources: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting plugin sources: {e}"))?;
    Ok(rows)
}

/// Sanity helper for callers/tests: catalogue size after sync.
pub fn catalogue_size(conn: &Connection) -> Result<usize, String> {
    sync_bundle(conn)?;
    Ok(load_from_db(conn)?.len())
}
