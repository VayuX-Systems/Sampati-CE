//! Regression test for issue #86: every relative Markdown reference in a
//! bundled compliance pack README must resolve to a file that exists.
//!
//! The pack READMEs reference shared documents such as
//! `../COUNTING_RULES.md` in plain text (not only as Markdown links), so
//! this test scans for relative `.md` paths in both forms and asserts
//! each target exists on disk. It runs in the normal backend CI job, so
//! a dead pack README reference fails CI instead of reaching users.

use std::fs;
use std::path::{Path, PathBuf};

fn plugins_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins")
        .canonicalize()
        .expect("backend/plugins directory must exist")
}

/// Extract relative `.md` path references from Markdown text.
///
/// Matches plain references like `../COUNTING_RULES.md` and Markdown link
/// targets like `[rules](../COUNTING_RULES.md)`. Absolute URLs are ignored
/// because they never start with `.` or a bare file name token here.
fn relative_md_refs(text: &str) -> Vec<String> {
    let mut refs = Vec::new();
    for token in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | '`' | ','
            )
    }) {
        let token = token.trim_end_matches(['.', ';', ':']);
        if !token.ends_with(".md") {
            continue;
        }
        if token.contains("://") || token.starts_with('/') {
            continue;
        }
        // Only relative references: ../x.md, ./x.md or a bare x.md name.
        let is_relative =
            token.starts_with("../") || token.starts_with("./") || !token.contains('/');
        if is_relative && !refs.contains(&token.to_string()) {
            refs.push(token.to_string());
        }
    }
    refs
}

#[test]
fn pack_readme_relative_md_refs_resolve() {
    let plugins = plugins_dir();
    let mut readmes = vec![plugins.join("README.md")];
    let mut pack_dirs: Vec<PathBuf> = fs::read_dir(&plugins)
        .expect("read backend/plugins")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_dir())
        .collect();
    pack_dirs.sort();
    assert_eq!(
        pack_dirs.len(),
        8,
        "expected 8 bundled packs in {}",
        plugins.display()
    );
    for dir in &pack_dirs {
        readmes.push(dir.join("README.md"));
    }

    let mut broken = Vec::new();
    for readme in &readmes {
        let text =
            fs::read_to_string(readme).unwrap_or_else(|e| panic!("read {}: {e}", readme.display()));
        let base = readme.parent().expect("README has a parent directory");
        for reference in relative_md_refs(&text) {
            let target = base.join(&reference);
            if !target.is_file() {
                broken.push(format!("{} -> {}", readme.display(), reference));
            }
        }
    }

    assert!(
        broken.is_empty(),
        "dead relative .md references in pack READMEs:\n{}",
        broken.join("\n")
    );
}

#[test]
fn shared_pack_docs_exist() {
    let plugins = plugins_dir();
    for doc in [
        "COUNTING_RULES.md",
        "ASSURANCE_LABELING.md",
        "EVIDENCE_REGISTRY.md",
        "GAPS_AND_NEXT_STEPS.md",
    ] {
        assert!(
            plugins.join(doc).is_file(),
            "shared pack document missing: backend/plugins/{doc}"
        );
    }
}
