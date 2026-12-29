// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::notifications::{
    Notification, NotificationChannel, NotificationEvent, NotificationPreferences, email_message,
    jira_issue_payload, slack_payload, teams_payload,
};

fn notification() -> Notification {
    Notification {
        event: NotificationEvent::NewFinding,
        summary: "MFA not enforced for 3 users".into(),
        entity_ref: "finding-42".into(),
        occurred_at: "2026-12-29T00:00:00Z".into(),
    }
}

#[test]
fn preferences_are_opt_in_with_no_spam_defaults() {
    let prefs = NotificationPreferences::default();
    for channel in [
        NotificationChannel::Email,
        NotificationChannel::Slack,
        NotificationChannel::Teams,
        NotificationChannel::Jira,
    ] {
        assert!(!prefs.should_send(channel, NotificationEvent::NewFinding));
    }
    let prefs = NotificationPreferences {
        slack_enabled: true,
        muted_events: vec![NotificationEvent::EvidenceExpiring],
        ..Default::default()
    };
    assert!(prefs.should_send(NotificationChannel::Slack, NotificationEvent::NewFinding));
    assert!(!prefs.should_send(
        NotificationChannel::Slack,
        NotificationEvent::EvidenceExpiring
    ));
    assert!(!prefs.should_send(NotificationChannel::Email, NotificationEvent::NewFinding));
}

#[test]
fn every_event_type_builds_deliverable_payloads() {
    for event in [
        NotificationEvent::NewFinding,
        NotificationEvent::OverdueRemediation,
        NotificationEvent::EvidenceExpiring,
        NotificationEvent::CollectionFailure,
    ] {
        let note = Notification {
            event,
            ..notification()
        };
        assert!(
            slack_payload(&note)["text"]
                .as_str()
                .unwrap()
                .contains(event.title())
        );
        assert_eq!(teams_payload(&note)["type"], "message");
        let (subject, body) = email_message(&note);
        assert!(subject.contains(event.title()));
        assert!(body.contains("finding-42"));
        let jira = jira_issue_payload(&note, "SEC");
        assert_eq!(jira["fields"]["project"]["key"], "SEC");
    }
}

#[test]
fn dedup_key_is_stable_and_carried_into_jira_labels() {
    let note = notification();
    assert_eq!(note.dedup_key(), notification().dedup_key());
    let other = Notification {
        entity_ref: "finding-43".into(),
        ..notification()
    };
    assert_ne!(note.dedup_key(), other.dedup_key());
    let jira = jira_issue_payload(&note, "SEC");
    let labels = jira["fields"]["labels"].as_array().unwrap();
    assert!(labels.iter().any(|l| l.as_str() == Some(&note.dedup_key())));
}
