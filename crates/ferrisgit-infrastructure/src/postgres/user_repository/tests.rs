use super::*;

#[sqlx::test(migrations = "../../migrations")]
async fn creating_then_finding_a_user_by_username_returns_it(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = repo
        .create(NewUser {
            username: "florian".to_string(),
            email: "florian@example.com".to_string(),
            password_hash: "hash".to_string(),
            is_admin: true,
        })
        .await
        .unwrap();

    let found = repo.find_by_username("florian").await.unwrap().unwrap();
    assert_eq!(found.id, created.id);
    assert!(found.is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn finding_an_unknown_username_returns_none(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    assert!(repo.find_by_username("nobody").await.unwrap().is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn count_reflects_the_number_of_users(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    assert_eq!(repo.count().await.unwrap(), 0);
    repo.create(NewUser {
        username: "a".to_string(),
        email: "a@example.com".to_string(),
        password_hash: "h".to_string(),
        is_admin: false,
    })
    .await
    .unwrap();
    assert_eq!(repo.count().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_email_changes_it_and_returns_the_updated_user(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = repo
        .create(NewUser {
            username: "florian".to_string(),
            email: "old@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();

    let updated = repo
        .update_email(created.id, "new@example.com".to_string())
        .await
        .unwrap();

    assert_eq!(updated.email, "new@example.com");
    let refetched = repo.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(refetched.email, "new@example.com");
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_email_for_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let result = repo
        .update_email(Uuid::new_v4(), "new@example.com".to_string())
        .await;
    assert!(matches!(result, Err(DomainError::NotFound(_))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_password_hash_changes_it(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = repo
        .create(NewUser {
            username: "florian".to_string(),
            email: "f@example.com".to_string(),
            password_hash: "old-hash".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();

    repo.update_password_hash(created.id, "new-hash".to_string())
        .await
        .unwrap();

    let refetched = repo.find_by_id(created.id).await.unwrap().unwrap();
    assert_eq!(refetched.password_hash, "new-hash");
}

#[sqlx::test(migrations = "../../migrations")]
async fn naming_an_invited_account_sets_its_name_and_password_at_once(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let invited = create_user(&repo, "invite-0123456789ab", false).await;
    create_user(&repo, "marie", false).await;

    let taken = repo
        .set_username_and_password_hash(invited.id, "marie".to_string(), "new-hash".to_string())
        .await;
    repo.set_username_and_password_hash(invited.id, "bob".to_string(), "new-hash".to_string())
        .await
        .unwrap();

    assert!(
        matches!(&taken, Err(DomainError::Conflict(m)) if m == "username already taken"),
        "{taken:?}"
    );
    let refetched = repo.find_by_id(invited.id).await.unwrap().unwrap();
    assert_eq!(refetched.username, "bob");
    assert_eq!(refetched.password_hash, "new-hash");
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_password_hash_for_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let result = repo
        .update_password_hash(Uuid::new_v4(), "new-hash".to_string())
        .await;
    assert!(matches!(result, Err(DomainError::NotFound(_))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_matches_on_username_and_is_never_scoped(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let match_user = repo
        .create(NewUser {
            username: "florian-widgets".to_string(),
            email: "f@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();
    repo.create(NewUser {
        username: "someone-else".to_string(),
        email: "s@example.com".to_string(),
        password_hash: "h".to_string(),
        is_admin: false,
    })
    .await
    .unwrap();

    let results = repo.search("widgets", 8).await.unwrap();

    assert_eq!(
        results.iter().map(|u| u.id).collect::<Vec<_>>(),
        vec![match_user.id]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_excludes_a_negated_term_while_still_matching_the_positive_one(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let wanted = repo
        .create(NewUser {
            username: "widget external".to_string(),
            email: "a@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();
    let excluded = repo
        .create(NewUser {
            username: "widget internal".to_string(),
            email: "b@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();

    let results = repo.search("widget -internal", 8).await.unwrap();

    assert_eq!(
        results.iter().map(|u| u.id).collect::<Vec<_>>(),
        vec![wanted.id]
    );
    assert!(!results.iter().any(|u| u.id == excluded.id));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_freshly_created_user_starts_at_token_epoch_zero(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = repo
        .create(NewUser {
            username: "florian".to_string(),
            email: "f@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();

    assert_eq!(repo.get_token_epoch(created.id).await.unwrap(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn bump_token_epoch_increments_it_and_is_cumulative(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = repo
        .create(NewUser {
            username: "florian".to_string(),
            email: "f@example.com".to_string(),
            password_hash: "h".to_string(),
            is_admin: false,
        })
        .await
        .unwrap();

    repo.bump_token_epoch(created.id).await.unwrap();
    assert_eq!(repo.get_token_epoch(created.id).await.unwrap(), 1);

    repo.bump_token_epoch(created.id).await.unwrap();
    assert_eq!(repo.get_token_epoch(created.id).await.unwrap(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn get_token_epoch_for_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    assert!(matches!(
        repo.get_token_epoch(Uuid::new_v4()).await,
        Err(DomainError::NotFound(_))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn bump_token_epoch_for_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    assert!(matches!(
        repo.bump_token_epoch(Uuid::new_v4()).await,
        Err(DomainError::NotFound(_))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_language_starts_unset_and_can_be_chosen_then_cleared(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = create_user(&repo, "florian", false).await;
    assert_eq!(repo.language(created.id).await.unwrap(), None);

    // The columns take every language FerrisGit is translated into.
    for language in Language::ALL {
        repo.set_language(created.id, Some(language)).await.unwrap();
        assert_eq!(repo.language(created.id).await.unwrap(), Some(language));
    }

    repo.set_language(created.id, None).await.unwrap();
    assert_eq!(repo.language(created.id).await.unwrap(), None);

    for result in [
        repo.set_language(Uuid::new_v4(), Some(Language::English))
            .await,
        repo.language(Uuid::new_v4()).await.map(|_| ()),
        repo.last_language(Uuid::new_v4()).await.map(|_| ()),
    ] {
        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_last_language_used_is_kept_apart_from_the_one_chosen(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = create_user(&repo, "florian", false).await;
    let other = create_user(&repo, "alice", false).await;
    assert_eq!(repo.last_language(created.id).await.unwrap(), None);

    for language in Language::ALL {
        repo.set_last_language(created.id, language).await.unwrap();
        assert_eq!(
            repo.last_language(created.id).await.unwrap(),
            Some(language)
        );
    }
    assert_eq!(repo.language(created.id).await.unwrap(), None);
    assert_eq!(repo.last_language(other.id).await.unwrap(), None);
    // Nothing to remember it on, and nothing to report either.
    repo.set_last_language(Uuid::new_v4(), Language::French)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_theme_starts_unset_and_keeps_the_one_chosen(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let created = create_user(&repo, "florian", false).await;
    assert_eq!(repo.theme(created.id).await.unwrap(), None);

    for theme in [Theme::Dark, Theme::Light, Theme::System] {
        repo.set_theme(created.id, theme).await.unwrap();
        assert_eq!(repo.theme(created.id).await.unwrap(), Some(theme));
    }

    for result in [
        repo.set_theme(Uuid::new_v4(), Theme::Dark).await,
        repo.theme(Uuid::new_v4()).await.map(|_| ()),
    ] {
        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }
}

async fn create_user(repo: &PostgresUserRepository, username: &str, is_admin: bool) -> User {
    repo.create(NewUser {
        username: username.to_string(),
        email: format!("{username}@example.com"),
        password_hash: "h".to_string(),
        is_admin,
    })
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn count_admins_counts_only_the_admins(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    assert_eq!(repo.count_admins().await.unwrap(), 0);
    create_user(&repo, "root", true).await;
    create_user(&repo, "alice", false).await;
    create_user(&repo, "carol", true).await;

    assert_eq!(repo.count_admins().await.unwrap(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_promotes_and_demotes(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;

    repo.set_admin(alice.id, true).await.unwrap();
    assert!(repo.find_by_id(alice.id).await.unwrap().unwrap().is_admin);
    assert_eq!(repo.count_admins().await.unwrap(), 2);

    repo.set_admin(alice.id, false).await.unwrap();
    assert!(!repo.find_by_id(alice.id).await.unwrap().unwrap().is_admin);
    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_is_idempotent(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;

    repo.set_admin(root.id, true).await.unwrap();
    repo.set_admin(alice.id, false).await.unwrap();

    assert!(repo.find_by_id(root.id).await.unwrap().unwrap().is_admin);
    assert!(!repo.find_by_id(alice.id).await.unwrap().unwrap().is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_refuses_to_demote_the_last_admin(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let root = create_user(&repo, "root", true).await;
    create_user(&repo, "alice", false).await;

    let result = repo.set_admin(root.id, false).await;

    assert!(
        matches!(&result, Err(DomainError::Conflict(m)) if m == "cannot remove the last administrator"),
        "{result:?}"
    );
    assert!(
        repo.find_by_id(root.id).await.unwrap().unwrap().is_admin,
        "the refused demotion changed nothing"
    );
}

async fn invite_pending(pool: &PgPool, user_id: Uuid) {
    sqlx::query("INSERT INTO user_invitations (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '1 day')").bind(user_id).bind(user_id.to_string()).execute(pool).await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_still_pending_activation_does_not_count(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    invite_pending(&pool, carol.id).await;

    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_refuses_to_demote_the_last_active_admin_even_with_an_invited_admin_around(
    pool: PgPool,
) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    invite_pending(&pool, carol.id).await;

    let result = repo.set_admin(root.id, false).await;

    assert!(
        matches!(&result, Err(DomainError::Conflict(m)) if m == "cannot remove the last administrator"),
        "{result:?}"
    );
    assert!(repo.find_by_id(root.id).await.unwrap().unwrap().is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_still_pending_activation_can_always_be_demoted(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    invite_pending(&pool, carol.id).await;

    repo.set_admin(carol.id, false).await.unwrap();

    assert!(!repo.find_by_id(carol.id).await.unwrap().unwrap().is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn once_the_invited_admin_activates_the_other_admin_may_step_down(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    invite_pending(&pool, carol.id).await;
    sqlx::query("DELETE FROM user_invitations WHERE user_id = $1")
        .bind(carol.id)
        .execute(&pool)
        .await
        .unwrap(); // what activation does

    repo.set_admin(root.id, false).await.unwrap();

    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

async fn reset_pending(pool: &PgPool, user_id: Uuid) {
    sqlx::query("INSERT INTO password_reset_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '1 hour')").bind(user_id).bind(user_id.to_string()).execute(pool).await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_with_a_pending_password_reset_does_not_count(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    reset_pending(&pool, carol.id).await;

    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_refuses_to_demote_the_last_active_admin_while_the_other_admin_has_a_pending_reset(
    pool: PgPool,
) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    reset_pending(&pool, carol.id).await;

    let result = repo.set_admin(root.id, false).await;

    assert!(
        matches!(&result, Err(DomainError::Conflict(m)) if m == "cannot remove the last administrator"),
        "{result:?}"
    );
    assert!(repo.find_by_id(root.id).await.unwrap().unwrap().is_admin);

    sqlx::query("DELETE FROM password_reset_tokens WHERE user_id = $1")
        .bind(carol.id)
        .execute(&pool)
        .await
        .unwrap(); // what using the link does
    repo.set_admin(root.id, false).await.unwrap();
    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_with_a_pending_password_reset_can_always_be_demoted(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    reset_pending(&pool, carol.id).await;

    repo.set_admin(carol.id, false).await.unwrap();

    assert!(!repo.find_by_id(carol.id).await.unwrap().unwrap().is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_admin_for_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    create_user(&repo, "root", true).await;

    assert!(matches!(
        repo.set_admin(Uuid::new_v4(), true).await,
        Err(DomainError::NotFound(_))
    ));
    assert!(matches!(
        repo.set_admin(Uuid::new_v4(), false).await,
        Err(DomainError::NotFound(_))
    ));
}

/// Without the row locks both UPDATEs would succeed and leave zero admins.
#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_demotions_of_the_last_two_admins_leave_exactly_one(pool: PgPool) {
    let repo = std::sync::Arc::new(PostgresUserRepository::new(pool));
    let first = create_user(&repo, "root", true).await;
    let second = create_user(&repo, "carol", true).await;

    for _ in 0..20 {
        let (a, b) = tokio::join!(
            repo.set_admin(first.id, false),
            repo.set_admin(second.id, false)
        );

        assert_eq!(
            [&a, &b].iter().filter(|r| r.is_ok()).count(),
            1,
            "{a:?} / {b:?}"
        );
        assert!(
            [&a, &b]
                .iter()
                .any(|r| matches!(r, Err(DomainError::Conflict(_)))),
            "{a:?} / {b:?}"
        );
        assert_eq!(repo.count_admins().await.unwrap(), 1);
        repo.set_admin(first.id, true).await.unwrap();
        repo.set_admin(second.id, true).await.unwrap();
    }
}

fn is_last_admin_conflict<T: std::fmt::Debug>(result: &Result<T, DomainError>) -> bool {
    matches!(result, Err(DomainError::Conflict(m)) if m == "cannot remove the last administrator")
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_removes_the_user(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;

    repo.delete(alice.id, root.id).await.unwrap();

    assert!(repo.find_by_id(alice.id).await.unwrap().is_none());
    assert!(repo.find_by_id(root.id).await.unwrap().is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_of_an_unknown_user_is_not_found(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    let root = create_user(&repo, "root", true).await;

    assert!(matches!(
        repo.delete(Uuid::new_v4(), root.id).await,
        Err(DomainError::NotFound(_))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_refuses_the_last_active_admin_and_changes_nothing(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;

    let result = repo.delete(root.id, alice.id).await;

    assert!(is_last_admin_conflict(&result), "{result:?}");
    assert!(repo.find_by_id(root.id).await.unwrap().is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_counts_only_active_admins_toward_the_floor(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let carol = create_user(&repo, "carol", true).await;
    let dave = create_user(&repo, "dave", true).await;
    invite_pending(&pool, carol.id).await;
    reset_pending(&pool, dave.id).await;

    let result = repo.delete(root.id, carol.id).await;
    assert!(is_last_admin_conflict(&result), "{result:?}");

    repo.delete(carol.id, root.id).await.unwrap();
    sqlx::query("DELETE FROM password_reset_tokens WHERE user_id = $1")
        .bind(dave.id)
        .execute(&pool)
        .await
        .unwrap(); // what using the link does
    repo.delete(root.id, dave.id).await.unwrap();
    assert_eq!(repo.count_admins().await.unwrap(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_deletions_of_the_last_two_admins_leave_exactly_one(pool: PgPool) {
    let repo = std::sync::Arc::new(PostgresUserRepository::new(pool));
    for round in 0..20 {
        let first = create_user(&repo, &format!("root-{round}"), true).await;
        let second = create_user(&repo, &format!("carol-{round}"), true).await;

        let (a, b) = tokio::join!(
            repo.delete(first.id, second.id),
            repo.delete(second.id, first.id)
        );

        assert_eq!(
            [&a, &b].iter().filter(|r| r.is_ok()).count(),
            1,
            "{a:?} / {b:?}"
        );
        assert!(
            [&a, &b].iter().any(|r| is_last_admin_conflict(r)),
            "{a:?} / {b:?}"
        );
        assert_eq!(repo.count_admins().await.unwrap(), 1);
        let survivor = if a.is_ok() { second.id } else { first.id };
        sqlx::query("UPDATE users SET is_admin = false WHERE id = $1")
            .bind(survivor)
            .execute(&repo.pool)
            .await
            .unwrap();
    }
}

async fn seed_repository(
    pool: &PgPool,
    owner_id: Uuid,
    name: &str,
    group_id: Option<Uuid>,
) -> Uuid {
    sqlx::query_scalar("INSERT INTO repositories (owner_id, name, disk_path, group_id) VALUES ($1, $2, $3, $4) RETURNING id")
            .bind(owner_id)
            .bind(name)
            .bind(format!("{owner_id}/{name}.git"))
            .bind(group_id)
            .fetch_one(pool)
            .await
            .unwrap()
}

async fn seed_group(pool: &PgPool, name: &str, created_by: Uuid) -> Uuid {
    sqlx::query_scalar("INSERT INTO groups (name, created_by) VALUES ($1, $2) RETURNING id")
        .bind(name)
        .bind(created_by)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn repository_ids(pool: &PgPool) -> Vec<Uuid> {
    sqlx::query_scalar("SELECT id FROM repositories ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_removes_the_personal_repositories_in_the_same_transaction_and_returns_them(
    pool: PgPool,
) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let first = seed_repository(&pool, alice.id, "first", None).await;
    let second = seed_repository(&pool, alice.id, "second", None).await;
    let roots = seed_repository(&pool, root.id, "infra", None).await;

    let deleted = repo.delete(alice.id, root.id).await.unwrap();

    let mut returned: Vec<(Uuid, String, String)> = deleted
        .iter()
        .map(|r| (r.id, r.name.clone(), r.disk_path.clone()))
        .collect();
    returned.sort();
    let mut expected = vec![
        (
            first,
            "first".to_string(),
            format!("{}/first.git", alice.id),
        ),
        (
            second,
            "second".to_string(),
            format!("{}/second.git", alice.id),
        ),
    ];
    expected.sort();
    assert_eq!(returned, expected);
    assert!(
        deleted
            .iter()
            .all(|r| r.owner_id == alice.id && r.group_id.is_none())
    );
    assert_eq!(repository_ids(&pool).await, vec![roots]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_deletion_keeps_every_personal_repository(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let roots = seed_repository(&pool, root.id, "infra", None).await;

    let result = repo.delete(root.id, alice.id).await;

    assert!(is_last_admin_conflict(&result), "{result:?}");
    assert_eq!(repository_ids(&pool).await, vec![roots]);
}

/// With the user as their own heir, group repos would cascade-delete with the account.
#[sqlx::test(migrations = "../../migrations")]
async fn delete_refuses_the_user_as_their_own_heir_and_changes_nothing(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let group_id = seed_group(&pool, "acme", alice.id).await;
    seed_repository(&pool, alice.id, "api", Some(group_id)).await;
    seed_repository(&pool, alice.id, "hello", None).await;

    let result = repo.delete(alice.id, alice.id).await;

    assert!(
        matches!(&result, Err(DomainError::Validation(_))),
        "{result:?}"
    );
    assert!(repo.find_by_id(alice.id).await.unwrap().is_some());
    assert_eq!(repository_ids(&pool).await.len(), 2);
}

async fn add_member(pool: &PgPool, group_id: Uuid, user_id: Uuid, role: &str) {
    sqlx::query("INSERT INTO group_members (group_id, user_id, role) VALUES ($1, $2, $3)")
        .bind(group_id)
        .bind(user_id)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
}

async fn seed_subgroup(pool: &PgPool, name: &str, parent: Uuid, created_by: Uuid) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO groups (parent_group_id, name, created_by) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(parent)
    .bind(name)
    .bind(created_by)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn is_last_maintainer_conflict<T: std::fmt::Debug>(
    result: &Result<T, DomainError>,
    path: &str,
) -> bool {
    matches!(result, Err(DomainError::Conflict(m)) if *m == format!("the user is the last maintainer of the group {path}; promote another member first"))
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_refuses_the_last_maintainer_of_a_group_chain_before_any_write(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let bob = create_user(&repo, "bob", false).await;
    let acme = seed_group(&pool, "acme", bob.id).await;
    add_member(&pool, acme, bob.id, "reader").await;
    let backend = seed_subgroup(&pool, "backend", acme, alice.id).await;
    add_member(&pool, backend, alice.id, "maintainer").await;
    let alices = seed_repository(&pool, alice.id, "hello", None).await;

    let result = repo.delete(alice.id, root.id).await;

    assert!(
        is_last_maintainer_conflict(&result, "acme/backend"),
        "{result:?}"
    );
    assert!(repo.find_by_id(alice.id).await.unwrap().is_some());
    assert_eq!(repository_ids(&pool).await, vec![alices]);

    sqlx::query(
        "UPDATE group_members SET role = 'maintainer' WHERE group_id = $1 AND user_id = $2",
    )
    .bind(acme)
    .bind(bob.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(repo.delete(alice.id, root.id).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_does_not_let_the_users_own_grants_cover_each_other(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let acme = seed_group(&pool, "acme", alice.id).await;
    add_member(&pool, acme, alice.id, "maintainer").await;
    let backend = seed_subgroup(&pool, "backend", acme, alice.id).await;
    add_member(&pool, backend, alice.id, "maintainer").await;
    let bob = create_user(&repo, "bob", false).await;
    add_member(&pool, acme, bob.id, "reader").await;

    let result = repo.delete(alice.id, root.id).await;

    assert!(
        matches!(&result, Err(DomainError::Conflict(m)) if m.starts_with("the user is the last maintainer of the group ")),
        "{result:?}"
    );
    assert!(repo.find_by_id(alice.id).await.unwrap().is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_group_with_no_other_member_goes_to_the_heir(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let acme = seed_group(&pool, "acme", alice.id).await;
    add_member(&pool, acme, alice.id, "maintainer").await;
    add_member(&pool, acme, root.id, "reader").await;

    repo.delete(alice.id, root.id).await.unwrap();

    let members: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT user_id, role FROM group_members WHERE group_id = $1")
            .bind(acme)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(members, [(root.id, "maintainer".to_string())]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_deletions_of_a_groups_last_two_maintainers_leave_exactly_one(pool: PgPool) {
    let repo = std::sync::Arc::new(PostgresUserRepository::new(pool.clone()));
    let root = create_user(&repo, "root", true).await;
    let reader = create_user(&repo, "reader", false).await;
    for round in 0..20 {
        let alice = create_user(&repo, &format!("alice-{round}"), false).await;
        let bob = create_user(&repo, &format!("bob-{round}"), false).await;
        let group = seed_group(&pool, &format!("acme-{round}"), alice.id).await;
        add_member(&pool, group, alice.id, "maintainer").await;
        add_member(&pool, group, bob.id, "maintainer").await;
        add_member(&pool, group, reader.id, "reader").await;

        let (a, b) = tokio::join!(repo.delete(alice.id, root.id), repo.delete(bob.id, root.id));

        assert_eq!(
            [&a, &b].iter().filter(|r| r.is_ok()).count(),
            1,
            "{a:?} / {b:?}"
        );
        assert!(
            [&a, &b]
                .iter()
                .any(|r| is_last_maintainer_conflict(r, &format!("acme-{round}"))),
            "{a:?} / {b:?}"
        );
        let maintainers: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM group_members WHERE group_id = $1 AND role = 'maintainer'",
        )
        .bind(group)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(maintainers, 1);
    }
}

/// A group repo's `owner_id` cascades on user deletion, so the repo must go to the heir instead.
#[sqlx::test(migrations = "../../migrations")]
async fn delete_hands_the_group_repositories_the_user_created_to_the_heir(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let bob = create_user(&repo, "bob", false).await;
    let group_id = seed_group(&pool, "acme", bob.id).await;
    let alices = seed_repository(&pool, alice.id, "api", Some(group_id)).await;
    let bobs = seed_repository(&pool, bob.id, "web", Some(group_id)).await;

    repo.delete(alice.id, root.id).await.unwrap();

    let owners: Vec<(Uuid, Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT id, owner_id, group_id FROM repositories ORDER BY name")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        owners,
        vec![
            (alices, root.id, Some(group_id)),
            (bobs, bob.id, Some(group_id))
        ]
    );
}

/// Content the user wrote but doesn't own survives with no author; what they owned cascades.
#[sqlx::test(migrations = "../../migrations")]
async fn delete_keeps_what_the_user_wrote_elsewhere_with_its_author_set_to_null(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    let root = create_user(&repo, "root", true).await;
    let alice = create_user(&repo, "alice", false).await;
    let bob = create_user(&repo, "bob", false).await;
    let bobs_repository = seed_repository(&pool, bob.id, "hello", None).await;
    let group_id = seed_group(&pool, "acme", alice.id).await;
    let group_repository = seed_repository(&pool, bob.id, "in-acme", Some(group_id)).await;
    let merge_request_id: Uuid = sqlx::query_scalar("INSERT INTO merge_requests (repository_id, author_id, source_branch, target_branch, title) VALUES ($1, $2, 'feature', 'main', 't') RETURNING id")
            .bind(bobs_repository)
            .bind(alice.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let bobs_merge_request: Uuid = sqlx::query_scalar("INSERT INTO merge_requests (repository_id, author_id, source_branch, target_branch, title) VALUES ($1, $2, 'fix', 'main', 't') RETURNING id")
            .bind(bobs_repository)
            .bind(bob.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let comment_id: Uuid = sqlx::query_scalar("INSERT INTO merge_request_comments (merge_request_id, author_id, body) VALUES ($1, $2, 'lgtm') RETURNING id")
            .bind(bobs_merge_request)
            .bind(alice.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let release_id: Uuid = sqlx::query_scalar("INSERT INTO releases (repository_id, tag_name, title, author_id) VALUES ($1, 'v1', 'v1', $2) RETURNING id")
            .bind(bobs_repository)
            .bind(alice.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let asset_id: Uuid = sqlx::query_scalar("INSERT INTO release_assets (release_id, filename, content_type, size_bytes, disk_path, uploaded_by) VALUES ($1, 'a.txt', 'text/plain', 1, 'x', $2) RETURNING id")
            .bind(release_id)
            .bind(alice.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO issues (repository_id, number, author_id, title, description, status, kind) VALUES ($1, 1, $2, 'bug', '', 'todo', 'bug')").bind(bobs_repository).bind(alice.id).execute(&pool).await.unwrap();

    repo.delete(alice.id, root.id).await.unwrap();

    let group: Option<Uuid> = sqlx::query_scalar("SELECT created_by FROM groups WHERE id = $1")
        .bind(group_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let merge_request: Option<Uuid> =
        sqlx::query_scalar("SELECT author_id FROM merge_requests WHERE id = $1")
            .bind(merge_request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let comment: Option<Uuid> =
        sqlx::query_scalar("SELECT author_id FROM merge_request_comments WHERE id = $1")
            .bind(comment_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let release: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM releases WHERE id = $1")
        .bind(release_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let asset: Option<Uuid> =
        sqlx::query_scalar("SELECT uploaded_by FROM release_assets WHERE id = $1")
            .bind(asset_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (group, merge_request, comment, release, asset),
        (None, None, None, None, None)
    );
    let group_repository_owner: Uuid =
        sqlx::query_scalar("SELECT owner_id FROM repositories WHERE id = $1")
            .bind(group_repository)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(group_repository_owner, bob.id);
    let issues: i64 = sqlx::query_scalar("SELECT count(*) FROM issues WHERE repository_id = $1")
        .bind(bobs_repository)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        issues, 0,
        "the issues a user filed cascade with them (0001, `issues_author_id_fkey`)"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_never_matches_on_email(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool);
    repo.create(NewUser {
        username: "florian".to_string(),
        email: "gadget-lover@example.com".to_string(),
        password_hash: "h".to_string(),
        is_admin: false,
    })
    .await
    .unwrap();

    let results = repo.search("gadget-lover", 8).await.unwrap();

    assert!(results.is_empty());
}

async fn seed(pool: &PgPool, username: &str, email: &str, created_at: DateTime<Utc>) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (username, email, password_hash, created_at) VALUES ($1, $2, 'h', $3) RETURNING id").bind(username).bind(email).bind(created_at).fetch_one(pool).await.unwrap()
}

// Postgres lower() follows the database locale for non-ASCII characters, so these tests stick to ASCII case pairs.
#[sqlx::test(migrations = "../../migrations")]
async fn finding_by_username_ignoring_case_matches_any_casing(pool: PgPool) {
    let alice = seed(&pool, "alice", "alice@example.com", Utc::now()).await;
    seed(&pool, "bob", "bob@example.com", Utc::now()).await;
    let repo = PostgresUserRepository::new(pool);

    for probe in ["alice", "Alice", "ALICE", "aLiCe"] {
        assert_eq!(
            repo.find_by_username_ignore_case(probe)
                .await
                .unwrap()
                .map(|u| u.id),
            Some(alice),
            "{probe}"
        );
    }
    assert!(
        repo.find_by_username_ignore_case("alic")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo.find_by_username_ignore_case("alice ")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo.find_by_username_ignore_case("nobody")
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn finding_by_username_ignoring_case_returns_the_stored_casing_and_every_field(pool: PgPool) {
    let stored = seed(&pool, "MixedCase", "mixed@example.com", Utc::now()).await;
    let repo = PostgresUserRepository::new(pool);

    let found = repo
        .find_by_username_ignore_case("mixedcase")
        .await
        .unwrap()
        .unwrap();

    assert_eq!(found.id, stored);
    assert_eq!(found.username, "MixedCase");
    assert_eq!(found.email, "mixed@example.com");
    assert_eq!(found.password_hash, "h");
    assert!(!found.is_admin);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_like_wildcard_in_the_probe_is_not_a_pattern(pool: PgPool) {
    seed(&pool, "alice", "alice@example.com", Utc::now()).await;
    let repo = PostgresUserRepository::new(pool);

    assert!(
        repo.find_by_username_ignore_case("al%")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo.find_by_username_ignore_case("a_ice")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo.find_by_email_ignore_case("%@example.com")
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn finding_by_email_ignoring_case_matches_any_casing(pool: PgPool) {
    let alice = seed(&pool, "alice", "Alice@Example.com", Utc::now()).await;
    seed(&pool, "bob", "bob@example.com", Utc::now()).await;
    let repo = PostgresUserRepository::new(pool);

    for probe in [
        "alice@example.com",
        "ALICE@EXAMPLE.COM",
        "Alice@Example.com",
    ] {
        assert_eq!(
            repo.find_by_email_ignore_case(probe)
                .await
                .unwrap()
                .map(|u| u.id),
            Some(alice),
            "{probe}"
        );
    }
    assert!(
        repo.find_by_email_ignore_case("alice@example.org")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo.find_by_email_ignore_case("nobody@example.com")
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn listing_orders_by_creation_time_then_id(pool: PgPool) {
    let base = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let newest = seed(
        &pool,
        "newest",
        "n@example.com",
        base + chrono::Duration::hours(2),
    )
    .await;
    let oldest = seed(&pool, "oldest", "o@example.com", base).await;
    let tie_a = seed(
        &pool,
        "tie-a",
        "ta@example.com",
        base + chrono::Duration::hours(1),
    )
    .await;
    let tie_b = seed(
        &pool,
        "tie-b",
        "tb@example.com",
        base + chrono::Duration::hours(1),
    )
    .await;
    let (tie_first, tie_second) = if tie_a < tie_b {
        (tie_a, tie_b)
    } else {
        (tie_b, tie_a)
    };
    let repo = PostgresUserRepository::new(pool);

    let listed: Vec<Uuid> = repo
        .list(100)
        .await
        .unwrap()
        .into_iter()
        .map(|u| u.id)
        .collect();

    assert_eq!(listed, vec![oldest, tie_first, tie_second, newest]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn listing_honours_the_limit_and_keeps_the_oldest(pool: PgPool) {
    let base = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let first = seed(&pool, "first", "1@example.com", base).await;
    let second = seed(
        &pool,
        "second",
        "2@example.com",
        base + chrono::Duration::minutes(1),
    )
    .await;
    seed(
        &pool,
        "third",
        "3@example.com",
        base + chrono::Duration::minutes(2),
    )
    .await;
    let repo = PostgresUserRepository::new(pool);

    let listed: Vec<Uuid> = repo
        .list(2)
        .await
        .unwrap()
        .into_iter()
        .map(|u| u.id)
        .collect();

    assert_eq!(listed, vec![first, second]);
    assert!(repo.list(0).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn listing_an_empty_table_is_empty_and_maps_every_column(pool: PgPool) {
    let repo = PostgresUserRepository::new(pool.clone());
    assert!(repo.list(10).await.unwrap().is_empty());

    let created_at = DateTime::from_timestamp_micros(1_700_000_000_123_456).unwrap();
    let id: Uuid = sqlx::query_scalar("INSERT INTO users (username, email, password_hash, is_admin, created_at) VALUES ('root', 'root@example.com', 'hash', true, $1) RETURNING id")
            .bind(created_at)
            .fetch_one(&pool)
            .await
            .unwrap();

    let listed = repo.list(10).await.unwrap();

    assert_eq!(listed.len(), 1);
    assert_eq!(
        (
            listed[0].id,
            listed[0].username.as_str(),
            listed[0].email.as_str(),
            listed[0].password_hash.as_str(),
            listed[0].is_admin
        ),
        (id, "root", "root@example.com", "hash", true)
    );
    assert_eq!(listed[0].created_at, created_at);
}
