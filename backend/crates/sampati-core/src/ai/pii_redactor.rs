use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

const D_TABLE: [[usize; 10]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
    [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
    [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
    [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
    [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
    [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
    [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
    [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
    [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
];

const P_TABLE: [[usize; 10]; 8] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
    [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
    [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
    [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
    [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
    [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
    [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
];

static GSTIN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-3]\d[A-Z]{5}\d{4}[A-Z][1-9A-Z]Z[0-9A-Z]\b").unwrap());
static PAN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z]{5}\d{4}[A-Z]\b").unwrap());
static AADHAAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[2-9]\d{3}[\s-]?\d{4}[\s-]?\d{4}\b").unwrap());
static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b").unwrap());
static PHONE_IN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\+91[\s-]?|\b0)?\b[6-9]\d{9}\b").unwrap());

pub fn verhoeff_valid(digits: &str) -> bool {
    if digits.len() != 12 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut c = 0usize;
    for (idx, b) in digits.bytes().rev().enumerate() {
        let d = (b - b'0') as usize;
        c = D_TABLE[c][P_TABLE[idx % 8][d]];
    }
    c == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RedactionResult {
    pub redacted_text: String,
    pub counts: BTreeMap<String, usize>,
}

fn replace_and_count(
    input: &str,
    re: &Regex,
    label: &str,
    token: &str,
    counts: &mut BTreeMap<String, usize>,
) -> String {
    let mut matched = 0usize;
    let out = re
        .replace_all(input, |_caps: &Captures| {
            matched += 1;
            token
        })
        .to_string();
    if matched > 0 {
        *counts.entry(label.to_string()).or_insert(0) += matched;
    }
    out
}

pub fn redact_indian_pii(input: &str) -> RedactionResult {
    let mut counts = BTreeMap::new();

    // Order matters: GSTIN includes an embedded PAN substring, so redact GSTIN before PAN.
    let step1 = replace_and_count(input, &GSTIN_RE, "GSTIN", "[REDACTED_GSTIN]", &mut counts);
    let step2 = replace_and_count(&step1, &PAN_RE, "PAN", "[REDACTED_PAN]", &mut counts);

    let mut aadhaar_count = 0usize;
    let step3 = AADHAAR_RE
        .replace_all(&step2, |caps: &Captures| {
            let m = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let digits: String = m.chars().filter(char::is_ascii_digit).collect();
            if verhoeff_valid(&digits) {
                aadhaar_count += 1;
                "[REDACTED_AADHAAR]".to_string()
            } else {
                m.to_string()
            }
        })
        .to_string();
    if aadhaar_count > 0 {
        counts.insert("AADHAAR".to_string(), aadhaar_count);
    }

    let step4 = replace_and_count(&step3, &EMAIL_RE, "EMAIL", "[REDACTED_EMAIL]", &mut counts);
    let step5 = replace_and_count(
        &step4,
        &PHONE_IN_RE,
        "PHONE_IN",
        "[REDACTED_PHONE_IN]",
        &mut counts,
    );

    RedactionResult {
        redacted_text: step5,
        counts,
    }
}
