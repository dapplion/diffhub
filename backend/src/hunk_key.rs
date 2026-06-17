//! Content-addressed hunk identity so "viewed" survives force-push / rebase.
//!
//! Two tiers (see plan):
//!   content_hash = blake3(path ⊕ changed lines)              — survives context drift
//!   context_hash = blake3(path ⊕ ±3 context ⊕ changed lines) — disambiguates twins
//! Line numbers / `@@` offsets are NEVER hashed — that's the whole point.

use serde::Serialize;

use crate::diff::{DiffLine, Hunk, LineKind};

const CONTEXT_RADIUS: usize = 3;

#[derive(Debug, Clone, Serialize)]
pub struct HunkKeys {
    pub content_hash: String,
    pub context_hash: String,
    /// True if another hunk in the same file shares this `content_hash`.
    pub ambiguous_content: bool,
}

fn normalize(line: &str) -> String {
    // Strip trailing whitespace and any stray CR; keep interior/leading whitespace
    // (indentation changes are real changes a reviewer wants to re-review).
    line.trim_end().to_string()
}

/// Compute (content_hash, context_hash) for one hunk. Ambiguity is filled in later
/// once all hunks in the file are known (see [`compute_file_keys`]).
fn hashes(path: &str, hunk: &Hunk) -> (String, String) {
    let changed: Vec<String> = hunk
        .lines
        .iter()
        .filter_map(|l| match l.kind {
            LineKind::Add => Some(format!("+{}", normalize(&l.content))),
            LineKind::Del => Some(format!("-{}", normalize(&l.content))),
            _ => None,
        })
        .collect();

    // Leading context = context lines before the first changed line (last N).
    // Trailing context = context lines after the last changed line (first N).
    let first_changed = hunk
        .lines
        .iter()
        .position(|l| matches!(l.kind, LineKind::Add | LineKind::Del));
    let last_changed = hunk
        .lines
        .iter()
        .rposition(|l| matches!(l.kind, LineKind::Add | LineKind::Del));

    let (leading, trailing): (Vec<String>, Vec<String>) = match (first_changed, last_changed) {
        (Some(f), Some(l)) => {
            let lead = context_run(&hunk.lines[..f], true);
            let trail = context_run(&hunk.lines[l + 1..], false);
            (lead, trail)
        }
        _ => (Vec::new(), Vec::new()),
    };

    let mut content = blake3::Hasher::new();
    content.update(path.as_bytes());
    content.update(b"\0");
    content.update(changed.join("\n").as_bytes());
    let content_hash = content.finalize().to_hex().to_string();

    let mut ctx = blake3::Hasher::new();
    ctx.update(path.as_bytes());
    ctx.update(b"\0");
    ctx.update(leading.join("\n").as_bytes());
    ctx.update(b"\0");
    ctx.update(changed.join("\n").as_bytes());
    ctx.update(b"\0");
    ctx.update(trailing.join("\n").as_bytes());
    let context_hash = ctx.finalize().to_hex().to_string();

    (content_hash, context_hash)
}

/// Collect up to CONTEXT_RADIUS context lines. `tail=true` keeps the last N (leading
/// context), `tail=false` keeps the first N (trailing context).
fn context_run(lines: &[DiffLine], tail: bool) -> Vec<String> {
    let ctx: Vec<String> = lines
        .iter()
        .filter(|l| matches!(l.kind, LineKind::Context))
        .map(|l| normalize(&l.content))
        .collect();
    if ctx.len() <= CONTEXT_RADIUS {
        ctx
    } else if tail {
        ctx[ctx.len() - CONTEXT_RADIUS..].to_vec()
    } else {
        ctx[..CONTEXT_RADIUS].to_vec()
    }
}

/// Compute keys for every hunk in a file, setting `ambiguous_content` where two hunks
/// share a content_hash.
pub fn compute_file_keys(path: &str, hunks: &[Hunk]) -> Vec<HunkKeys> {
    let raw: Vec<(String, String)> = hunks.iter().map(|h| hashes(path, h)).collect();

    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (c, _) in &raw {
        *counts.entry(c.as_str()).or_insert(0) += 1;
    }

    raw.iter()
        .map(|(content_hash, context_hash)| HunkKeys {
            ambiguous_content: counts.get(content_hash.as_str()).copied().unwrap_or(0) > 1,
            content_hash: content_hash.clone(),
            context_hash: context_hash.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_patch;

    #[test]
    fn key_stable_across_line_shift() {
        // Same logical change, different line numbers (as after inserting code above).
        let a = parse_patch("@@ -10,3 +10,3 @@ fn f()\n ctx1\n-old\n+new\n ctx2");
        let b = parse_patch("@@ -42,3 +50,3 @@ fn f()\n ctx1\n-old\n+new\n ctx2");
        let ka = compute_file_keys("src/x.rs", &a);
        let kb = compute_file_keys("src/x.rs", &b);
        assert_eq!(ka[0].content_hash, kb[0].content_hash);
        assert_eq!(ka[0].context_hash, kb[0].context_hash);
    }

    #[test]
    fn key_changes_when_content_changes() {
        let a = parse_patch("@@ -1,1 +1,1 @@\n-old\n+new");
        let b = parse_patch("@@ -1,1 +1,1 @@\n-old\n+different");
        let ka = compute_file_keys("src/x.rs", &a);
        let kb = compute_file_keys("src/x.rs", &b);
        assert_ne!(ka[0].content_hash, kb[0].content_hash);
    }

    #[test]
    fn path_disambiguates_identical_change() {
        let h = parse_patch("@@ -1,1 +1,1 @@\n-old\n+new");
        let ka = compute_file_keys("a.rs", &h);
        let kb = compute_file_keys("b.rs", &h);
        assert_ne!(ka[0].content_hash, kb[0].content_hash);
    }

    #[test]
    fn twin_changes_flagged_ambiguous_but_context_differs() {
        // Two identical one-line changes in the same file, different surrounding context.
        let hunks =
            parse_patch("@@ -1,3 +1,3 @@\n alpha\n-x\n+y\n@@ -20,3 +20,3 @@\n omega\n-x\n+y");
        let keys = compute_file_keys("f.rs", &hunks);
        assert_eq!(keys[0].content_hash, keys[1].content_hash); // same changed lines
        assert!(keys[0].ambiguous_content);
        assert!(keys[1].ambiguous_content);
        assert_ne!(keys[0].context_hash, keys[1].context_hash); // context saves us
    }
}
