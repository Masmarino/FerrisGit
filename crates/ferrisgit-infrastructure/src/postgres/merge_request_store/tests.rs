use ferrisgit_domain::diff::DiffSide;
use ferrisgit_domain::merge_request::{MergeRequestReviewPort, ReviewDecision};
use ferrisgit_domain::merge_request_comment::{MergeRequestCommentPort, NewMergeRequestComment};
use ferrisgit_domain::repository::{RepositoryStorePort, RepositoryVisibility};
use ferrisgit_domain::text_limits::Page;
use ferrisgit_domain::user::{NewUser, UserRepositoryPort};

use super::*;
use crate::postgres::test_support::seed_owned_repository;

async fn seed_repository(pool: &PgPool) -> Uuid {
    seed_owned_repository(pool, "florian").await.1
}

async fn seed_second_user(pool: &PgPool, username: &str) -> Uuid {
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    users
        .create(NewUser {
            username: username.to_string(),
            email: format!("{username}@example.com"),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap()
        .id
}

fn new_mr(repository_id: Uuid, author_id: Uuid) -> NewMergeRequest {
    NewMergeRequest {
        repository_id,
        author_id,
        source_branch: "feature".to_string(),
        target_branch: "main".to_string(),
        title: "Add feature".to_string(),
        description: "Some description".to_string(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn creating_then_finding_a_merge_request_returns_it(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);

    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    assert_eq!(created.status, MergeRequestStatus::Open);
    assert_eq!(created.merge_commit_sha, None);

    let found = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(found.title, "Add feature");
    assert_eq!(found.source_branch, "feature");
    assert_eq!(found.target_branch, "main");
}

#[sqlx::test(migrations = "../../migrations")]
async fn mark_merged_sets_status_and_the_merge_commit_sha(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store.mark_merged(created.id, "deadbeef").await.unwrap();

    let found = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(found.status, MergeRequestStatus::Merged);
    assert_eq!(found.merge_commit_sha, Some("deadbeef".to_string()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn mark_closed_sets_status_and_closed_at(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store.mark_closed(created.id).await.unwrap();

    let found = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(found.status, MergeRequestStatus::Closed);
    assert!(found.closed_at.is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn mark_merged_on_an_already_closed_merge_request_returns_a_conflict(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store.mark_merged(created.id, "deadbeef").await.unwrap();

    let second_attempt = store.mark_closed(created.id).await;

    assert!(matches!(second_attempt, Err(DomainError::Conflict(_))));
    let found = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(found.status, MergeRequestStatus::Merged);
    assert_eq!(found.merge_commit_sha, Some("deadbeef".to_string()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn adding_then_listing_comments_returns_them_oldest_first(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "first".to_string(),
            reply_to_id: None,
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();
    store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "second".to_string(),
            reply_to_id: None,
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();

    let comments = store.list_comments(mr.id).await.unwrap();

    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].body, "first");
    assert_eq!(comments[1].body, "second");
}

#[sqlx::test(migrations = "../../migrations")]
async fn add_comment_round_trips_an_inline_anchor_and_a_reply(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let root = store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "why this line?".to_string(),
            reply_to_id: None,
            anchor: Some(ferrisgit_domain::merge_request_comment::CommentAnchor {
                file_path: "README.md".to_string(),
                line_number: 2,
                end_line: None,
                side: DiffSide::New,
                anchor_content: "line 2\n".to_string(),
            }),
            suggested_content: None,
        })
        .await
        .unwrap();
    assert_eq!(root.file_path.as_deref(), Some("README.md"));
    assert_eq!(root.line_number, Some(2));
    assert_eq!(root.side, Some(DiffSide::New));
    assert!(root.reply_to_id.is_none());

    let reply = store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "good question".to_string(),
            reply_to_id: Some(root.id),
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();
    assert_eq!(reply.reply_to_id, Some(root.id));
    assert!(
        reply.file_path.is_none(),
        "a reply's own row has no anchor of its own — the use case layer is what copies the root's anchor onto a reply before calling add_comment, not the store"
    );

    let comments = store.list_comments(mr.id).await.unwrap();
    assert_eq!(comments.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn add_comment_round_trips_a_multi_line_suggestion_and_mark_comment_applied_sets_it_applied(
    pool: PgPool,
) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let suggestion = store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "swap this block".to_string(),
            reply_to_id: None,
            anchor: Some(ferrisgit_domain::merge_request_comment::CommentAnchor {
                file_path: "README.md".to_string(),
                line_number: 2,
                end_line: Some(3),
                side: DiffSide::New,
                anchor_content: "line 2\nline 3\n".to_string(),
            }),
            suggested_content: Some("replacement 2\nreplacement 3\n".to_string()),
        })
        .await
        .unwrap();
    assert_eq!(suggestion.end_line, Some(3));
    assert_eq!(
        suggestion.suggested_content.as_deref(),
        Some("replacement 2\nreplacement 3\n")
    );
    assert!(suggestion.applied_at.is_none());

    let applied = store
        .mark_comment_applied(suggestion.id, "deadbeef")
        .await
        .unwrap();
    assert!(applied.applied_at.is_some());
    assert_eq!(applied.applied_commit_sha.as_deref(), Some("deadbeef"));

    let comments = store.list_comments(mr.id).await.unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].applied_commit_sha.as_deref(), Some("deadbeef"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn mark_comment_applied_on_a_non_existent_comment_is_not_found(pool: PgPool) {
    let store = PostgresMergeRequestStore::new(pool);

    let result = store.mark_comment_applied(Uuid::new_v4(), "deadbeef").await;

    assert!(matches!(result, Err(DomainError::NotFound(_))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_comment_starts_unresolved_and_set_comment_resolved_toggles_it(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    let root = store
        .add_comment(NewMergeRequestComment {
            merge_request_id: mr.id,
            author_id,
            body: "why?".to_string(),
            reply_to_id: None,
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();
    assert!(!root.resolved);

    store.set_comment_resolved(root.id, true).await.unwrap();
    let resolved = store.list_comments(mr.id).await.unwrap();
    assert!(resolved[0].resolved);

    store.set_comment_resolved(root.id, false).await.unwrap();
    let reopened = store.list_comments(mr.id).await.unwrap();
    assert!(!reopened[0].resolved);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_comment_resolved_on_a_non_existent_comment_is_not_found(pool: PgPool) {
    let store = PostgresMergeRequestStore::new(pool);

    let result = store.set_comment_resolved(Uuid::new_v4(), true).await;

    assert!(matches!(result, Err(DomainError::NotFound(_))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn upserting_a_review_twice_overwrites_rather_than_duplicates(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .upsert_review(mr.id, author_id, ReviewDecision::Approved, "sha1")
        .await
        .unwrap();
    let updated = store
        .upsert_review(mr.id, author_id, ReviewDecision::ChangesRequested, "sha2")
        .await
        .unwrap();

    assert_eq!(updated.decision, ReviewDecision::ChangesRequested);
    assert_eq!(updated.source_sha, "sha2");
    let listed = store.list_reviews(mr.id).await.unwrap();
    assert_eq!(
        listed.len(),
        1,
        "a second review from the same user must overwrite, not add a row"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_different_users_reviews_both_appear(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let other_id = users
        .create(ferrisgit_domain::user::NewUser {
            username: "alice".to_string(),
            email: "alice@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap()
        .id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .upsert_review(mr.id, author_id, ReviewDecision::Approved, "sha1")
        .await
        .unwrap();
    store
        .upsert_review(mr.id, other_id, ReviewDecision::ChangesRequested, "sha1")
        .await
        .unwrap();

    let listed = store.list_reviews(mr.id).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .any(|r| r.user_id == author_id && r.decision == ReviewDecision::Approved)
    );
    assert!(
        listed
            .iter()
            .any(|r| r.user_id == other_id && r.decision == ReviewDecision::ChangesRequested)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_reviews_resolves_the_reviewers_username(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let mr = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .upsert_review(mr.id, author_id, ReviewDecision::Approved, "sha1")
        .await
        .unwrap();

    let listed = store.list_reviews(mr.id).await.unwrap();
    assert_eq!(listed[0].username, "florian");
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_ranks_a_title_match_above_a_description_only_match(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let title_match = store
        .create(NewMergeRequest {
            repository_id,
            author_id,
            source_branch: "feature".to_string(),
            target_branch: "main".to_string(),
            title: "fix the parser".to_string(),
            description: String::new(),
        })
        .await
        .unwrap();
    let description_match = store
        .create(NewMergeRequest {
            repository_id,
            author_id,
            source_branch: "other".to_string(),
            target_branch: "main".to_string(),
            title: "unrelated".to_string(),
            description: "notes about how to fix the parser correctly".to_string(),
        })
        .await
        .unwrap();

    let results = store
        .search(&[repository_id], "fix the parser", 8)
        .await
        .unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].id, title_match.id);
    assert_eq!(results[1].id, description_match.id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_excludes_a_negated_term_while_still_matching_the_positive_one(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let wanted = store
        .create(NewMergeRequest {
            repository_id,
            author_id,
            source_branch: "feature-a".to_string(),
            target_branch: "main".to_string(),
            title: "widget for external use".to_string(),
            description: String::new(),
        })
        .await
        .unwrap();
    let excluded = store
        .create(NewMergeRequest {
            repository_id,
            author_id,
            source_branch: "feature-b".to_string(),
            target_branch: "main".to_string(),
            title: "widget for internal use".to_string(),
            description: String::new(),
        })
        .await
        .unwrap();

    let results = store
        .search(&[repository_id], "widget -internal", 8)
        .await
        .unwrap();

    assert_eq!(
        results.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![wanted.id]
    );
    assert!(!results.iter().any(|m| m.id == excluded.id));
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_never_returns_a_merge_request_outside_the_given_repository_ids(pool: PgPool) {
    let in_scope_repo = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let out_of_scope_repo = {
        let repos = crate::postgres::repository_store::PostgresRepositoryStore::new(pool.clone());
        repos
            .create(
                ferrisgit_domain::repository::NewRepository {
                    owner_id: author_id,
                    name: "other".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "other-path".to_string(),
            )
            .await
            .unwrap()
            .id
    };
    let store = PostgresMergeRequestStore::new(pool);
    let in_scope = store
        .create(NewMergeRequest {
            repository_id: in_scope_repo,
            author_id,
            source_branch: "f".to_string(),
            target_branch: "main".to_string(),
            title: "gizmo change".to_string(),
            description: String::new(),
        })
        .await
        .unwrap();
    store
        .create(NewMergeRequest {
            repository_id: out_of_scope_repo,
            author_id,
            source_branch: "f".to_string(),
            target_branch: "main".to_string(),
            title: "gizmo change too".to_string(),
            description: String::new(),
        })
        .await
        .unwrap();

    let results = store
        .search(&[in_scope_repo], "gizmo change", 8)
        .await
        .unwrap();

    assert_eq!(
        results.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![in_scope.id]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_authored_by_returns_only_open_mrs_authored_by_that_user(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let other_id = seed_second_user(&pool, "other").await;
    let store = PostgresMergeRequestStore::new(pool);

    let mine = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    store.create(new_mr(repository_id, other_id)).await.unwrap();
    let mine_merged = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    store.mark_merged(mine_merged.id, "abc123").await.unwrap();

    let results = store
        .list_authored_by(author_id, &[repository_id], 20)
        .await
        .unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, mine.id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_awaiting_review_by_excludes_own_mrs_and_already_reviewed_ones(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let reviewer_id = seed_second_user(&pool, "reviewer").await;
    let store = PostgresMergeRequestStore::new(pool);

    let own_mr = store
        .create(new_mr(repository_id, reviewer_id))
        .await
        .unwrap();
    let already_reviewed = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    store
        .upsert_review(
            already_reviewed.id,
            reviewer_id,
            ReviewDecision::Approved,
            "sha1",
        )
        .await
        .unwrap();
    let needs_review = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let results = store
        .list_awaiting_review_by(reviewer_id, &[repository_id], 20)
        .await
        .unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, needs_review.id);
    assert!(
        results.iter().all(|mr| mr.id != own_mr.id),
        "the reviewer's own MR must never appear in their own review queue"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_open_merge_request_whose_author_was_deleted_still_awaits_review(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let reviewer_id = seed_second_user(&pool, "reviewer").await;
    let gone_id = seed_second_user(&pool, "gone").await;
    let store = PostgresMergeRequestStore::new(pool.clone());
    let orphaned = store.create(new_mr(repository_id, gone_id)).await.unwrap();
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(gone_id)
        .execute(&pool)
        .await
        .unwrap();

    let results = store
        .list_awaiting_review_by(reviewer_id, &[repository_id], 20)
        .await
        .unwrap();

    assert_eq!(
        results
            .iter()
            .map(|mr| (mr.id, mr.author_id))
            .collect::<Vec<_>>(),
        vec![(orphaned.id, None)]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_fields_changes_title_and_description_but_not_other_fields(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .update_fields(
            created.id,
            "new title".to_string(),
            "new description".to_string(),
        )
        .await
        .unwrap();

    let found = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(found.title, "new title");
    assert_eq!(found.description, "new description");
    assert_eq!(found.status, MergeRequestStatus::Open);
    assert_eq!(found.source_branch, "feature");
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_milestone_assigns_then_clears_it(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool.clone());
    let created = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    assert_eq!(created.milestone_id, None);

    let milestone_id = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO milestones (id, title, repository_id) VALUES ($1, 'v1', $2)",
        milestone_id,
        repository_id
    )
    .execute(&pool)
    .await
    .unwrap();

    store
        .set_milestone(created.id, Some(milestone_id))
        .await
        .unwrap();
    let with_milestone = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(with_milestone.milestone_id, Some(milestone_id));

    store.set_milestone(created.id, None).await.unwrap();
    let cleared = store.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(cleared.milestone_id, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_for_repository_filtered_narrows_by_label_and_milestone(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool.clone());

    let matching = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    let other = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let label_id = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO labels (id, name, color, repository_id) VALUES ($1, 'Bug', '#dc2626', $2)",
        label_id,
        repository_id
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO merge_request_labels (merge_request_id, label_id) VALUES ($1, $2)",
        matching.id,
        label_id
    )
    .execute(&pool)
    .await
    .unwrap();

    let results = store
        .list_for_repository_filtered(repository_id, Some(vec![label_id]), None, Page::default())
        .await
        .unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, matching.id);
    assert!(!results.iter().any(|mr| mr.id == other.id));
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_for_repository_filtered_deduplicates_a_merge_request_matching_multiple_requested_labels(
    pool: PgPool,
) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool.clone());

    let doubly_tagged = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let bug_label_id = Uuid::new_v4();
    let urgent_label_id = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO labels (id, name, color, repository_id) VALUES ($1, 'Bug', '#dc2626', $2)",
        bug_label_id,
        repository_id
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO labels (id, name, color, repository_id) VALUES ($1, 'Urgent', '#f97316', $2)",
        urgent_label_id,
        repository_id
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO merge_request_labels (merge_request_id, label_id) VALUES ($1, $2)",
        doubly_tagged.id,
        bug_label_id
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO merge_request_labels (merge_request_id, label_id) VALUES ($1, $2)",
        doubly_tagged.id,
        urgent_label_id
    )
    .execute(&pool)
    .await
    .unwrap();

    // The LEFT JOIN gives one row per matching label; DISTINCT must collapse them to one per MR.
    let results = store
        .list_for_repository_filtered(
            repository_id,
            Some(vec![bug_label_id, urgent_label_id]),
            None,
            Page::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        results.len(),
        1,
        "an MR matching 2 of the requested labels must appear once, not once per matching label"
    );
    assert_eq!(results[0].id, doubly_tagged.id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_for_repository_filtered_narrows_by_milestone_only(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool.clone());

    let milestone_id = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO milestones (id, title, repository_id) VALUES ($1, 'v1', $2)",
        milestone_id,
        repository_id
    )
    .execute(&pool)
    .await
    .unwrap();

    let matching = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    store
        .set_milestone(matching.id, Some(milestone_id))
        .await
        .unwrap();
    let other = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    let results = store
        .list_for_repository_filtered(repository_id, None, Some(milestone_id), Page::default())
        .await
        .unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, matching.id);
    assert!(!results.iter().any(|mr| mr.id == other.id));
}

#[sqlx::test(migrations = "../../migrations")]
async fn comment_counts_counts_general_inline_and_reply_comments_per_merge_request(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let author_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool);
    let busy = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    let quiet = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();
    let silent = store
        .create(new_mr(repository_id, author_id))
        .await
        .unwrap();

    store
        .add_comment(NewMergeRequestComment {
            merge_request_id: busy.id,
            author_id,
            body: "general".to_string(),
            reply_to_id: None,
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();
    let root = store
        .add_comment(NewMergeRequestComment {
            merge_request_id: busy.id,
            author_id,
            body: "inline".to_string(),
            reply_to_id: None,
            anchor: Some(ferrisgit_domain::merge_request_comment::CommentAnchor {
                file_path: "README.md".to_string(),
                line_number: 2,
                end_line: None,
                side: DiffSide::New,
                anchor_content: "line 2\n".to_string(),
            }),
            suggested_content: None,
        })
        .await
        .unwrap();
    store
        .add_comment(NewMergeRequestComment {
            merge_request_id: busy.id,
            author_id,
            body: "reply".to_string(),
            reply_to_id: Some(root.id),
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();
    store
        .add_comment(NewMergeRequestComment {
            merge_request_id: quiet.id,
            author_id,
            body: "only".to_string(),
            reply_to_id: None,
            anchor: None,
            suggested_content: None,
        })
        .await
        .unwrap();

    let counts = store
        .comment_counts(&[busy.id, quiet.id, silent.id])
        .await
        .unwrap();

    assert_eq!(
        counts.get(&busy.id).copied(),
        Some(3),
        "general + inline + reply"
    );
    assert_eq!(counts.get(&quiet.id).copied(), Some(1));
    assert_eq!(
        counts.get(&silent.id).copied().unwrap_or(0),
        0,
        "a merge request without comments is absent or zero"
    );

    let only_quiet = store.comment_counts(&[quiet.id]).await.unwrap();
    assert!(!only_quiet.contains_key(&busy.id));
}

#[sqlx::test(migrations = "../../migrations")]
async fn comment_counts_of_an_empty_slice_is_an_empty_map(pool: PgPool) {
    let store = PostgresMergeRequestStore::new(pool);
    assert!(store.comment_counts(&[]).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_comment_whose_author_was_deleted_still_lists_without_an_author(pool: PgPool) {
    let repository_id = seed_repository(&pool).await;
    let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
    let owner_id = users.find_by_username("florian").await.unwrap().unwrap().id;
    let store = PostgresMergeRequestStore::new(pool.clone());
    let merge_request = store.create(new_mr(repository_id, owner_id)).await.unwrap();
    sqlx::query("INSERT INTO merge_request_comments (merge_request_id, author_id, body) VALUES ($1, NULL, 'orphaned')")
            .bind(merge_request.id)
            .execute(&pool)
            .await
            .unwrap();

    let comments = store.list_comments(merge_request.id).await.unwrap();

    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].author_id, None);
}
