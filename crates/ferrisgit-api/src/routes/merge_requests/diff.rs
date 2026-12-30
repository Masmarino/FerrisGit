use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue};
use ferrisgit_domain::diff::{DiffSide, FileChangeKind, FileDiff};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request::{MergeRequest, MergeRequestStatus};
use ferrisgit_domain::merge_request_comment::MergeRequestComment;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get};
use crate::state::AppState;

use super::find_accessible_merge_request;

/// Unchanged rows kept around each change, as Git does.
const CONTEXT_ROWS: usize = 3;
/// Past these, a bounded diff only names a file: its rows are asked for on their own.
const MAX_FILE_ROWS: usize = 1_000;
const MAX_DIFF_ROWS: usize = 10_000;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SplitDiffRow {
    old_line: Option<u32>,
    old_content: Option<String>,
    new_line: Option<u32>,
    new_content: Option<String>,
    kind: String,
}

#[derive(Serialize, JsonSchema)]
struct HunkResponse {
    rows: Vec<SplitDiffRow>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct FileDiffResponse {
    path: String,
    change: String,
    hunks: Vec<HunkResponse>,
    /// Rows of the file that `hunks` leaves out.
    hidden_rows: usize,
}

#[derive(Deserialize, JsonSchema)]
struct DiffQuery {
    /// Only this file.
    path: Option<String>,
    /// Every line of the files, not only those around the changes.
    #[serde(default)]
    full: bool,
    /// Leaves out the rows of the files that are too long to show at once.
    #[serde(default)]
    bounded: bool,
}

fn pair_diff_lines(lines: &[ferrisgit_domain::diff::DiffLine]) -> Vec<SplitDiffRow> {
    use ferrisgit_domain::diff::DiffLineKind;
    let mut rows = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        match line.kind {
            DiffLineKind::Context => {
                rows.push(SplitDiffRow {
                    old_line: line.old_line,
                    old_content: Some(line.content.clone()),
                    new_line: line.new_line,
                    new_content: Some(line.content.clone()),
                    kind: "context".to_string(),
                });
                i += 1;
            }
            DiffLineKind::Removed => {
                if let Some(next) = lines.get(i + 1)
                    && next.kind == DiffLineKind::Added
                {
                    rows.push(SplitDiffRow {
                        old_line: line.old_line,
                        old_content: Some(line.content.clone()),
                        new_line: next.new_line,
                        new_content: Some(next.content.clone()),
                        kind: "modified".to_string(),
                    });
                    i += 2;
                } else {
                    rows.push(SplitDiffRow {
                        old_line: line.old_line,
                        old_content: Some(line.content.clone()),
                        new_line: None,
                        new_content: None,
                        kind: "removed".to_string(),
                    });
                    i += 1;
                }
            }
            DiffLineKind::Added => {
                rows.push(SplitDiffRow {
                    old_line: None,
                    old_content: None,
                    new_line: line.new_line,
                    new_content: Some(line.content.clone()),
                    kind: "added".to_string(),
                });
                i += 1;
            }
        }
    }
    rows
}

fn change_kind_str(kind: FileChangeKind) -> &'static str {
    match kind {
        FileChangeKind::Added => "added",
        FileChangeKind::Modified => "modified",
        FileChangeKind::Deleted => "deleted",
        FileChangeKind::Binary => "binary",
        FileChangeKind::TooLarge => "too_large",
    }
}

impl SplitDiffRow {
    fn is_commented(&self, comments: &[&MergeRequestComment]) -> bool {
        comments.iter().any(|comment| {
            let line = match comment.side {
                Some(DiffSide::Old) => self.old_line,
                Some(DiffSide::New) => self.new_line,
                None => None,
            };
            let (Some(line), Some(start)) = (line, comment.line_number) else {
                return false;
            };
            let end = comment.end_line.unwrap_or(start);
            (i64::from(start)..=i64::from(end)).contains(&i64::from(line))
        })
    }
}

/// The parts of a file worth showing: its changes and its commented lines, with a few rows around each. A comment can be
/// on a line far from any change, and has to stay readable.
fn hunks_around_changes(
    rows: Vec<SplitDiffRow>,
    comments: &[&MergeRequestComment],
) -> Vec<HunkResponse> {
    let mut shown = vec![false; rows.len()];
    for (index, row) in rows.iter().enumerate() {
        if row.kind != "context" || row.is_commented(comments) {
            let end = (index + CONTEXT_ROWS + 1).min(rows.len());
            shown[index.saturating_sub(CONTEXT_ROWS)..end].fill(true);
        }
    }
    let mut hunks: Vec<HunkResponse> = Vec::new();
    let mut previous_shown = false;
    for (row, shown) in rows.into_iter().zip(shown) {
        if shown {
            if !previous_shown {
                hunks.push(HunkResponse { rows: vec![] });
            }
            if let Some(hunk) = hunks.last_mut() {
                hunk.rows.push(row);
            }
        }
        previous_shown = shown;
    }
    hunks
}

fn row_count(hunks: &[HunkResponse]) -> usize {
    hunks.iter().map(|hunk| hunk.rows.len()).sum()
}

fn file_response(
    file: FileDiff,
    comments: &[MergeRequestComment],
    query: &DiffQuery,
) -> FileDiffResponse {
    let mut hunks: Vec<HunkResponse> = file
        .hunks
        .iter()
        .map(|hunk| HunkResponse {
            rows: pair_diff_lines(&hunk.lines),
        })
        .collect();
    let total = row_count(&hunks);
    if !query.full {
        let on_this_file: Vec<&MergeRequestComment> = comments
            .iter()
            .filter(|comment| comment.file_path.as_deref() == Some(file.path.as_str()))
            .collect();
        hunks = hunks
            .into_iter()
            .flat_map(|hunk| hunks_around_changes(hunk.rows, &on_this_file))
            .collect();
    }
    FileDiffResponse {
        path: file.path,
        change: change_kind_str(file.change).to_string(),
        hidden_rows: total - row_count(&hunks),
        hunks,
    }
}

/// Empties the files that are too long, and those that come once the whole diff is.
fn bound(files: &mut [FileDiffResponse]) {
    let mut sent = 0;
    for file in files {
        let rows = row_count(&file.hunks);
        if rows > MAX_FILE_ROWS || sent + rows > MAX_DIFF_ROWS {
            file.hidden_rows += rows;
            file.hunks.clear();
        } else {
            sent += rows;
        }
    }
}

/// The source commit a diff was read at, to send back with a review or a merge.
const SOURCE_SHA_HEADER: &str = "ferrisgit-source-sha";

async fn diff(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
    Query(query): Query<DiffQuery>,
) -> Result<(HeaderMap, Json<Vec<FileDiffResponse>>), ApiError> {
    let (mr, repo) =
        find_accessible_merge_request(&state, user_id, merge_request_id, CollaboratorRole::Reader)
            .await?;
    // Read before the diff: a push in between then shows as a branch that moved, never as code that was read.
    let mut headers = HeaderMap::new();
    let source_sha = state
        .branch_reader
        .list_branches(&repo.disk_path)
        .await?
        .into_iter()
        .find(|branch| branch.name == mr.source_branch)
        .and_then(|branch| HeaderValue::from_str(&branch.tip_sha).ok());
    if let Some(source_sha) = source_sha {
        headers.insert(SOURCE_SHA_HEADER, source_sha);
    }
    let diffs = state
        .diff_reader
        .diff_branches(&repo.disk_path, &mr.source_branch, &mr.target_branch)
        .await?;
    let comments = state
        .merge_request_comments
        .list_comments(merge_request_id)
        .await?;
    let mut files: Vec<FileDiffResponse> = diffs
        .into_iter()
        .filter(|file| query.path.as_ref().is_none_or(|path| *path == file.path))
        .map(|file| file_response(file, &comments, &query))
        .collect();
    if query.bounded {
        bound(&mut files);
    }
    Ok((headers, Json(files)))
}

/// What `comments` are compared with, to tell whether they are outdated. `None` when nothing is: the merge request is
/// over, or nobody commented on the code.
pub(super) async fn live_diffs(
    state: &AppState,
    mr: &MergeRequest,
    repo: &Repository,
    comments: &[MergeRequestComment],
) -> Result<Option<Vec<FileDiff>>, DomainError> {
    let on_code = comments.iter().any(|comment| comment.file_path.is_some());
    if mr.status == MergeRequestStatus::Open && on_code {
        match state
            .diff_reader
            .diff_branches(&repo.disk_path, &mr.source_branch, &mr.target_branch)
            .await
        {
            Ok(diffs) => Ok(Some(diffs)),
            // Too large to be compared: the comments are still shown.
            Err(DomainError::Validation(_)) => Ok(None),
            Err(err) => Err(err),
        }
    } else {
        Ok(None)
    }
}

pub(super) fn router() -> ApiRouter {
    ApiRouter::new().route(
        "/merge-requests/{id}/diff",
        get(diff, "Get the diff of a merge request"),
    )
}

#[cfg(test)]
mod pairing_tests {
    use super::*;
    use ferrisgit_domain::diff::{DiffLine, DiffLineKind};

    fn context(n: u32, content: &str) -> DiffLine {
        DiffLine {
            kind: DiffLineKind::Context,
            content: content.to_string(),
            old_line: Some(n),
            new_line: Some(n),
        }
    }
    fn removed(n: u32, content: &str) -> DiffLine {
        DiffLine {
            kind: DiffLineKind::Removed,
            content: content.to_string(),
            old_line: Some(n),
            new_line: None,
        }
    }
    fn added(n: u32, content: &str) -> DiffLine {
        DiffLine {
            kind: DiffLineKind::Added,
            content: content.to_string(),
            old_line: None,
            new_line: Some(n),
        }
    }

    #[test]
    fn a_pure_context_run_pairs_each_line_with_itself() {
        let rows = pair_diff_lines(&[context(1, "a\n"), context(2, "b\n")]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, "context");
        assert_eq!(rows[0].old_line, Some(1));
        assert_eq!(rows[0].new_line, Some(1));
        assert_eq!(rows[0].old_content.as_deref(), Some("a\n"));
        assert_eq!(rows[0].new_content.as_deref(), Some("a\n"));
    }

    #[test]
    fn a_lone_addition_has_no_old_side() {
        let rows = pair_diff_lines(&[added(1, "new\n")]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "added");
        assert!(rows[0].old_line.is_none());
        assert!(rows[0].old_content.is_none());
        assert_eq!(rows[0].new_content.as_deref(), Some("new\n"));
    }

    #[test]
    fn a_lone_deletion_has_no_new_side() {
        let rows = pair_diff_lines(&[removed(1, "gone\n")]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "removed");
        assert!(rows[0].new_line.is_none());
        assert_eq!(rows[0].old_content.as_deref(), Some("gone\n"));
    }

    #[test]
    fn a_removed_line_immediately_followed_by_an_added_line_is_paired_into_one_modified_row() {
        let rows = pair_diff_lines(&[removed(1, "old text\n"), added(1, "new text\n")]);
        assert_eq!(
            rows.len(),
            1,
            "a delete+insert pair must become ONE row, not two"
        );
        assert_eq!(rows[0].kind, "modified");
        assert_eq!(rows[0].old_content.as_deref(), Some("old text\n"));
        assert_eq!(rows[0].new_content.as_deref(), Some("new text\n"));
    }

    #[test]
    fn a_mixed_hunk_pairs_correctly_end_to_end() {
        let rows = pair_diff_lines(&[
            context(1, "keep\n"),
            removed(2, "old\n"),
            added(2, "new\n"),
            added(3, "extra\n"),
        ]);
        assert_eq!(
            rows.len(),
            3,
            "context, then one modified pair, then one lone addition"
        );
        assert_eq!(rows[0].kind, "context");
        assert_eq!(rows[1].kind, "modified");
        assert_eq!(rows[2].kind, "added");
        assert_eq!(rows[2].new_content.as_deref(), Some("extra\n"));
    }
}

#[cfg(test)]
mod hunk_tests {
    use super::*;
    use chrono::Utc;
    use ferrisgit_domain::diff::{DiffLine, DiffLineKind, Hunk};

    /// A file of `length` lines whose lines in `changed` are rewritten.
    fn file(path: &str, length: u32, changed: &[u32]) -> FileDiff {
        let line = |kind, n: u32| DiffLine {
            kind,
            content: format!("{n}\n"),
            old_line: (kind != DiffLineKind::Added).then_some(n),
            new_line: (kind != DiffLineKind::Removed).then_some(n),
        };
        let lines = (1..=length)
            .flat_map(|n| {
                if changed.contains(&n) {
                    vec![line(DiffLineKind::Removed, n), line(DiffLineKind::Added, n)]
                } else {
                    vec![line(DiffLineKind::Context, n)]
                }
            })
            .collect();
        FileDiff {
            path: path.to_string(),
            change: FileChangeKind::Modified,
            hunks: vec![Hunk { lines }],
        }
    }

    fn comment(path: &str, side: DiffSide, start: i32, end: Option<i32>) -> MergeRequestComment {
        MergeRequestComment {
            id: Uuid::new_v4(),
            merge_request_id: Uuid::new_v4(),
            author_id: None,
            body: String::new(),
            created_at: Utc::now(),
            reply_to_id: None,
            file_path: Some(path.to_string()),
            line_number: Some(start),
            side: Some(side),
            anchor_content: None,
            resolved: false,
            end_line: end,
            suggested_content: None,
            applied_at: None,
            applied_commit_sha: None,
        }
    }

    const AROUND_CHANGES: DiffQuery = DiffQuery {
        path: None,
        full: false,
        bounded: false,
    };

    /// The first and last new line of each hunk.
    fn ranges(response: &FileDiffResponse) -> Vec<(u32, u32)> {
        let line = |row: Option<&SplitDiffRow>| row.and_then(|row| row.new_line).unwrap();
        response
            .hunks
            .iter()
            .map(|hunk| (line(hunk.rows.first()), line(hunk.rows.last())))
            .collect()
    }

    #[test]
    fn only_the_rows_around_the_changes_are_sent() {
        let response = file_response(file("a", 800, &[1, 400, 800]), &[], &AROUND_CHANGES);

        assert_eq!(ranges(&response), [(1, 4), (397, 403), (797, 800)]);
        assert_eq!(response.hidden_rows, 800 - 15);
    }

    #[test]
    fn changes_whose_context_touches_share_a_hunk() {
        let response = file_response(file("a", 100, &[50, 57]), &[], &AROUND_CHANGES);
        assert_eq!(ranges(&response), [(47, 60)]);

        let apart = file_response(file("a", 100, &[50, 58]), &[], &AROUND_CHANGES);
        assert_eq!(ranges(&apart), [(47, 53), (55, 61)]);
    }

    #[test]
    fn commented_lines_stay_visible_however_far_from_a_change() {
        let comments = [
            comment("a", DiffSide::New, 500, Some(502)),
            comment("a", DiffSide::Old, 700, None),
            comment("other", DiffSide::New, 300, None),
        ];
        let response = file_response(file("a", 800, &[10]), &comments, &AROUND_CHANGES);

        assert_eq!(ranges(&response), [(7, 13), (497, 505), (697, 703)]);
    }

    #[test]
    fn a_full_diff_holds_every_line() {
        let query = DiffQuery {
            full: true,
            ..AROUND_CHANGES
        };
        let response = file_response(file("a", 800, &[400]), &[], &query);

        assert_eq!(ranges(&response), [(1, 800)]);
        assert_eq!(response.hidden_rows, 0);
    }

    #[test]
    fn a_bounded_diff_names_the_long_files_and_those_past_the_total_without_their_rows() {
        let all: Vec<u32> = (1..=1_001).collect();
        let mut files: Vec<FileDiffResponse> = [("long", 1_001)]
            .into_iter()
            .chain((0..11).map(|_| ("short", 1_000)))
            .chain([("last", 0)])
            .map(|(path, rows)| file_response(file(path, rows, &all), &[], &AROUND_CHANGES))
            .collect();

        bound(&mut files);

        let hidden: Vec<usize> = files.iter().map(|file| file.hidden_rows).collect();
        assert_eq!(hidden[0], 1_001);
        assert_eq!(hidden[1..11], [0; 10], "10 000 rows fit");
        assert_eq!(hidden[11], 1_000);
        assert!(files[11].hunks.is_empty());
        assert_eq!(files.len(), 13, "every file is still named");
    }
}
