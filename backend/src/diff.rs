//! Unified-diff parsing and comment anchoring.
//!
//! Source of truth is the per-file `patch` string from
//! `gh api repos/{o}/{r}/pulls/{n}/files` — the same bytes GitHub itself counts
//! positions against, so our `(side, line)` and legacy `position` math match upstream.

use std::sync::OnceLock;

use anyhow::Result;
use regex::Regex;
use serde::Serialize;

use crate::models::Side;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Context,
    Add,
    Del,
    /// `\ No newline at end of file` marker — anchors to nothing.
    NoNewline,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
    Copied,
    Changed,
    Unchanged,
}

impl FileStatus {
    fn parse(s: &str) -> Self {
        match s {
            "added" => Self::Added,
            "modified" => Self::Modified,
            "removed" => Self::Removed,
            "renamed" => Self::Renamed,
            "copied" => Self::Copied,
            "unchanged" => Self::Unchanged,
            _ => Self::Changed,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffLine {
    pub kind: LineKind,
    /// Line number in the OLD (base) file — present for context & deletions.
    pub old_line: Option<u64>,
    /// Line number in the NEW (head) file — present for context & additions.
    pub new_line: Option<u64>,
    /// Content without the leading `+`/`-`/space prefix.
    pub content: String,
    /// 1-based offset within the file patch (GitHub legacy `position`). None for headers.
    pub position: Option<u64>,
}

impl DiffLine {
    /// The `(side, line)` anchor GitHub's reviews API expects for a comment on this line.
    /// Returns None for the no-newline marker (not commentable). The front end mirrors this
    /// mapping when a user clicks a line; kept here as the tested reference implementation.
    #[allow(dead_code)]
    pub fn anchor(&self) -> Option<(Side, u64)> {
        match self.kind {
            LineKind::Add => self.new_line.map(|l| (Side::Right, l)),
            LineKind::Context => self.new_line.map(|l| (Side::Right, l)),
            LineKind::Del => self.old_line.map(|l| (Side::Left, l)),
            LineKind::NoNewline => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Hunk {
    /// Order within the file (stable: both backend and front end parse the same patch).
    pub index: usize,
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    /// Text after the closing `@@` (the function/context heading GitHub emits). Display only.
    pub section_heading: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParsedFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: FileStatus,
    pub blob_sha: Option<String>,
    pub additions: u64,
    pub deletions: u64,
    pub is_binary: bool,
    pub language: Option<String>,
    /// Raw per-file unified patch (the GitHub `.patch` field). The front end feeds this
    /// to `react-diff-view`'s `parseDiff`; hunk order matches `hunks` below 1:1.
    pub patch: Option<String>,
    pub hunks: Vec<Hunk>,
}

fn hunk_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$").unwrap())
}

/// Parse a single file's unified `patch` string into hunks/lines.
///
/// `position` counts every line after the first `@@` header (the line just below the
/// first header is position 1), continuing across subsequent hunk headers — matching
/// GitHub's legacy diff-position semantics.
pub fn parse_patch(patch: &str) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let mut current: Option<Hunk> = None;
    let mut old_no = 0u64;
    let mut new_no = 0u64;
    let mut position = 0u64;
    let mut started = false;

    for raw in patch.split('\n') {
        if let Some(caps) = hunk_header_re().captures(raw) {
            if let Some(h) = current.take() {
                hunks.push(h);
            }
            let old_start = caps[1].parse().unwrap_or(0);
            let old_lines = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1);
            let new_start = caps[3].parse().unwrap_or(0);
            let new_lines = caps
                .get(4)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1);
            old_no = old_start;
            new_no = new_start;
            if started {
                // A subsequent hunk header itself occupies a position slot.
                position += 1;
            }
            started = true;
            current = Some(Hunk {
                index: hunks.len(),
                old_start,
                old_lines,
                new_start,
                new_lines,
                section_heading: caps[5].trim().to_string(),
                lines: Vec::new(),
            });
            continue;
        }

        let Some(hunk) = current.as_mut() else {
            continue; // skip anything before the first hunk header
        };

        position += 1;
        let (kind, first) = match raw.as_bytes().first() {
            Some(b'+') => (LineKind::Add, true),
            Some(b'-') => (LineKind::Del, true),
            Some(b'\\') => (LineKind::NoNewline, false),
            _ => (LineKind::Context, true),
        };
        let content = if first || raw.starts_with('\\') {
            raw.get(1..).unwrap_or("").to_string()
        } else {
            raw.to_string()
        };

        let line = match kind {
            LineKind::Add => {
                let l = new_no;
                new_no += 1;
                DiffLine {
                    kind,
                    old_line: None,
                    new_line: Some(l),
                    content,
                    position: Some(position),
                }
            }
            LineKind::Del => {
                let l = old_no;
                old_no += 1;
                DiffLine {
                    kind,
                    old_line: Some(l),
                    new_line: None,
                    content,
                    position: Some(position),
                }
            }
            LineKind::Context => {
                let (o, n) = (old_no, new_no);
                old_no += 1;
                new_no += 1;
                DiffLine {
                    kind,
                    old_line: Some(o),
                    new_line: Some(n),
                    content,
                    position: Some(position),
                }
            }
            LineKind::NoNewline => DiffLine {
                kind,
                old_line: None,
                new_line: None,
                content,
                position: None,
            },
        };
        hunk.lines.push(line);
    }

    if let Some(h) = current.take() {
        hunks.push(h);
    }
    hunks
}

/// Build `ParsedFile`s from the JSON array returned by `gh api .../pulls/{n}/files`.
pub fn parse_files(files_json: &serde_json::Value) -> Result<Vec<ParsedFile>> {
    let arr = files_json
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("expected a JSON array from .../files"))?;

    let mut out = Vec::with_capacity(arr.len());
    for f in arr {
        let path = f
            .get("filename")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let patch = f.get("patch").and_then(|v| v.as_str());
        let hunks = patch.map(parse_patch).unwrap_or_default();
        out.push(ParsedFile {
            language: language_for(&path),
            previous_path: f
                .get("previous_filename")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            status: FileStatus::parse(f.get("status").and_then(|v| v.as_str()).unwrap_or("")),
            blob_sha: f.get("sha").and_then(|v| v.as_str()).map(str::to_string),
            additions: f.get("additions").and_then(|v| v.as_u64()).unwrap_or(0),
            deletions: f.get("deletions").and_then(|v| v.as_u64()).unwrap_or(0),
            is_binary: patch.is_none(),
            patch: patch.map(str::to_string),
            hunks,
            path,
        });
    }
    Ok(out)
}

/// Best-effort language hint from file extension (for front-end syntax highlighting).
fn language_for(path: &str) -> Option<String> {
    let ext = path.rsplit('.').next()?;
    let lang = match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "java" => "java",
        "rb" => "ruby",
        "sh" | "bash" => "bash",
        "json" => "json",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "md" => "markdown",
        "html" => "markup",
        "css" => "css",
        "sol" => "solidity",
        _ => return None,
    };
    Some(lang.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_add_del_context_with_anchors() {
        // old lines 1..=3, new lines 1..=3: context, delete b, add B, context
        let patch = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c";
        let hunks = parse_patch(patch);
        assert_eq!(hunks.len(), 1);
        let h = &hunks[0];
        assert_eq!(h.old_start, 1);
        assert_eq!(h.new_start, 1);
        let l = &h.lines;
        assert_eq!(l[0].kind, LineKind::Context);
        assert_eq!(l[0].anchor(), Some((Side::Right, 1)));
        assert_eq!(l[1].kind, LineKind::Del);
        assert_eq!(l[1].anchor(), Some((Side::Left, 2)));
        assert_eq!(l[2].kind, LineKind::Add);
        assert_eq!(l[2].anchor(), Some((Side::Right, 2)));
        assert_eq!(l[3].kind, LineKind::Context);
        assert_eq!(l[3].old_line, Some(3));
        assert_eq!(l[3].new_line, Some(3));
    }

    #[test]
    fn positions_increase_across_hunks() {
        // two hunks; position is 1-based from first line after first header,
        // and the second @@ header consumes a position slot.
        let patch = "@@ -1,1 +1,2 @@\n a\n+x\n@@ -10,1 +11,1 @@\n z";
        let hunks = parse_patch(patch);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].lines[0].position, Some(1)); // " a"
        assert_eq!(hunks[0].lines[1].position, Some(2)); // "+x"
        // header "@@ -10.." is position 3, then " z" is position 4
        assert_eq!(hunks[1].lines[0].position, Some(4));
        assert_eq!(hunks[1].index, 1);
    }

    #[test]
    fn no_newline_marker_not_anchorable() {
        let patch = "@@ -1,1 +1,1 @@\n-old\n+new\n\\ No newline at end of file";
        let hunks = parse_patch(patch);
        let last = hunks[0].lines.last().unwrap();
        assert_eq!(last.kind, LineKind::NoNewline);
        assert_eq!(last.anchor(), None);
    }

    #[test]
    fn handles_omitted_counts() {
        // "@@ -1 +1 @@" means count defaults to 1 on both sides.
        let patch = "@@ -1 +1 @@\n-a\n+b";
        let hunks = parse_patch(patch);
        assert_eq!(hunks[0].old_lines, 1);
        assert_eq!(hunks[0].new_lines, 1);
        assert_eq!(hunks[0].lines[0].anchor(), Some((Side::Left, 1)));
        assert_eq!(hunks[0].lines[1].anchor(), Some((Side::Right, 1)));
    }
}
