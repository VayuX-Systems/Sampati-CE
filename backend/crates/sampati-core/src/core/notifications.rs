// SPDX-License-Identifier: AGPL-3.0-or-later
//! Notifications and ticketing payloads (issue #57).
//!
//! Event model, per-channel preferences (opt-in: no spam defaults) and
//! payload builders for email, Slack, Teams and Jira. Delivery itself
//! (SMTP, webhook POSTs with SSRF checks, Jira status sync) is the
//! remaining wiring; generic signed webhook delivery already exists in
//! `core::webhooks`. Payload builders are pure functions so they are
//! tested against mocked endpoints' expected shapes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationEvent {
    NewFinding,
    OverdueRemediation,
    EvidenceExpiring,
    CollectionFailure,
}

impl NotificationEvent {
    pub fn title(self) -> &'static str {
        match self {
            Self::NewFinding => "New finding",
            Self::OverdueRemediation => "Remediation overdue",
            Self::EvidenceExpiring => "Evidence expiring",
            Self::CollectionFailure => "Evidence collection failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationChannel {
    Email,
    Slack,
    Teams,
    Jira,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub event: NotificationEvent,
    pub summary: String,
    /// Stable reference to the thing the event is about (finding ID,
    /// evidence ID, plugin ID), used for deduplication.
    pub entity_ref: String,
    pub occurred_at: String,
}

impl Notification {
    /// Stable key so retries and Jira sync never create duplicates for
    /// the same event about the same entity.
    pub fn dedup_key(&self) -> String {
        let raw = format!("{:?}:{}", self.event, self.entity_ref);
        format!("sampati-{}", hex::encode(Sha256::digest(raw.as_bytes())))
    }

    fn headline(&self) -> String {
        format!("[Sampati] {}: {}", self.event.title(), self.summary)
    }
}

/// Per-user/per-channel preferences. Everything defaults to off: a
/// channel only receives events after explicit opt-in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPreferences {
    pub email_enabled: bool,
    pub slack_enabled: bool,
    pub teams_enabled: bool,
    pub jira_enabled: bool,
    pub muted_events: Vec<NotificationEvent>,
}

impl NotificationPreferences {
    pub fn should_send(&self, channel: NotificationChannel, event: NotificationEvent) -> bool {
        if self.muted_events.contains(&event) {
            return false;
        }
        match channel {
            NotificationChannel::Email => self.email_enabled,
            NotificationChannel::Slack => self.slack_enabled,
            NotificationChannel::Teams => self.teams_enabled,
            NotificationChannel::Jira => self.jira_enabled,
        }
    }
}

pub fn slack_payload(notification: &Notification) -> serde_json::Value {
    serde_json::json!({
        "text": notification.headline(),
        "blocks": [
            {
                "type": "section",
                "text": { "type": "mrkdwn", "text": format!("*{}*", notification.headline()) }
            },
            {
                "type": "context",
                "elements": [{
                    "type": "mrkdwn",
                    "text": format!(
                        "Ref {} · {} · {}",
                        notification.entity_ref,
                        notification.occurred_at,
                        notification.dedup_key()
                    )
                }]
            }
        ]
    })
}

pub fn teams_payload(notification: &Notification) -> serde_json::Value {
    serde_json::json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [
                    {
                        "type": "TextBlock",
                        "text": notification.headline(),
                        "weight": "Bolder",
                        "wrap": true
                    },
                    {
                        "type": "TextBlock",
                        "text": format!(
                            "Ref {} · {}",
                            notification.entity_ref, notification.occurred_at
                        ),
                        "wrap": true
                    }
                ]
            }
        }]
    })
}

/// Returns `(subject, body)` for an email notification.
pub fn email_message(notification: &Notification) -> (String, String) {
    let body = format!(
        "{}\n\nReference: {}\nOccurred at: {}\nDedup key: {}\n\n\
         You are receiving this because notifications are enabled for \
         this event in Sampati CE.\n",
        notification.summary,
        notification.entity_ref,
        notification.occurred_at,
        notification.dedup_key()
    );
    (notification.headline(), body)
}

/// Jira Cloud create-issue payload. The dedup key is carried as a label
/// so sync can search for an existing ticket before creating a new one.
pub fn jira_issue_payload(notification: &Notification, project_key: &str) -> serde_json::Value {
    serde_json::json!({
        "fields": {
            "project": { "key": project_key },
            "summary": notification.headline(),
            "issuetype": { "name": "Task" },
            "labels": ["sampati", &notification.dedup_key()],
            "description": {
                "type": "doc",
                "version": 1,
                "content": [{
                    "type": "paragraph",
                    "content": [{
                        "type": "text",
                        "text": format!(
                            "{} (ref {}, {})",
                            notification.summary,
                            notification.entity_ref,
                            notification.occurred_at
                        )
                    }]
                }]
            }
        }
    })
}
