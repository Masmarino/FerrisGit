use std::path::PathBuf;
use std::sync::Arc;

use crate::first_setup_lock::FirstSetupLocks;
use crate::login_rate_limiter::LoginRateLimiter;
use crate::mfa_rate_limiter::MfaRateLimiter;

use ferrisgit_application::job_execution_resolver::JobExecutionResolver;
use ferrisgit_application::mailer::Mailer;
use ferrisgit_application::merge_request_activity::MergeRequestActivity;
use ferrisgit_application::passkey_ceremonies::PasskeyCeremonies;
use ferrisgit_application::readers_only_notifications::ReadersOnlyNotifications;
use ferrisgit_application::single_use_tokens::SingleUseTokens;
use ferrisgit_application::use_cases::create_pipeline::CreatePipelineUseCase;
use ferrisgit_application::use_cases::job_artifacts::JobArtifactsUseCase;
use ferrisgit_application::use_cases::job_environment::JobEnvironments;
use ferrisgit_application::use_cases::job_reports::JobReportsUseCase;
use ferrisgit_application::use_cases::mentions::NotifyMentionsUseCase;
use ferrisgit_application::use_cases::mfa::MfaService;
use ferrisgit_application::use_cases::passkeys::{PasskeyService, build_webauthn};
use ferrisgit_application::use_cases::pipeline_schedules::PipelineSchedulesUseCase;
use ferrisgit_application::use_cases::protected_branches::ProtectedBranches;
use ferrisgit_application::use_cases::purge_expired_job_logs::PurgeExpiredJobLogsUseCase;
use ferrisgit_application::use_cases::push_mirrors::{MirrorLocks, PushMirrorsUseCase};
use ferrisgit_application::use_cases::record_findings::RecordFindingsUseCase;
use ferrisgit_application::use_cases::record_metrics_snapshot::RecordMetricsSnapshotUseCase;
use ferrisgit_application::use_cases::report_job_result::ReportJobResultUseCase;
use ferrisgit_application::use_cases::repository_profile::{
    PROFILE_CACHE_CAPACITY, RepositoryProfileCache,
};
use ferrisgit_application::use_cases::runners::RunnersUseCase;
use ferrisgit_application::use_cases::sweep_pending_accounts::SweepPendingAccountsUseCase;
use ferrisgit_domain::access_token::{AccessTokenRepositoryPort, DeviceAuthorizationPort};
use ferrisgit_domain::api_token::ApiTokenRepositoryPort;
use ferrisgit_domain::apply_suggestion_executor::ApplySuggestionExecutorPort;
use ferrisgit_domain::audit::{AuditLogPort, EventPublisherPort};
use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::branch_file_writer::BranchFileWriterPort;
use ferrisgit_domain::diff::DiffReaderPort;
use ferrisgit_domain::email::SmtpSettingsPort;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::finding::FindingStorePort;
use ferrisgit_domain::group::GroupStorePort;
use ferrisgit_domain::group_membership::GroupMembershipPort;
use ferrisgit_domain::health::{HealthCheckPort, StorageHealthCheckPort};
use ferrisgit_domain::invitation::{PendingAccountPort, UserInvitationPort};
use ferrisgit_domain::issue::IssueStorePort;
use ferrisgit_domain::issue_comment::IssueCommentPort;
use ferrisgit_domain::issue_type::IssueTypeStorePort;
use ferrisgit_domain::job::{JobLogRetentionPort, JobStorePort};
use ferrisgit_domain::job_artifacts::{JobArtifactStoragePort, JobArtifactStorePort};
use ferrisgit_domain::job_containers::{DockerInJobsPort, JobCloneTokenPort};
use ferrisgit_domain::job_execution::JobExecutionPort;
use ferrisgit_domain::job_reports::{JobReportStoragePort, JobReportStorePort, JobTokenPort};
use ferrisgit_domain::label::LabelStorePort;
use ferrisgit_domain::merge_executor::MergeExecutorPort;
use ferrisgit_domain::merge_request::{MergeRequestReviewPort, MergeRequestStorePort};
use ferrisgit_domain::merge_request_comment::MergeRequestCommentPort;
use ferrisgit_domain::merge_request_event::MergeRequestEventPort;
use ferrisgit_domain::metrics_snapshot::MetricsSnapshotRepositoryPort;
use ferrisgit_domain::mfa::{MfaPendingTokenPort, TotpCredentialPort};
use ferrisgit_domain::milestone::MilestoneStorePort;
use ferrisgit_domain::notification::NotificationStorePort;
use ferrisgit_domain::password_reset::PasswordResetPort;
use ferrisgit_domain::pipeline::PipelineStorePort;
use ferrisgit_domain::pipeline_events::PipelineEventPublisherPort;
use ferrisgit_domain::pipeline_file_reader::PipelineFileReaderPort;
use ferrisgit_domain::pipeline_schedule::PipelineScheduleStorePort;
use ferrisgit_domain::public_pages::{PublicCatalogPort, PublicPagesSettingsPort};
use ferrisgit_domain::push_mirror::{PushMirrorPusherPort, PushMirrorStorePort};
use ferrisgit_domain::reaction::ReactionStorePort;
use ferrisgit_domain::registration::RegistrationSettingsPort;
use ferrisgit_domain::release::ReleaseStorePort;
use ferrisgit_domain::release_asset_storage::ReleaseAssetStoragePort;
use ferrisgit_domain::repository::{Repository, RepositoryStorePort};
use ferrisgit_domain::repository_collaborator::RepositoryCollaboratorStorePort;
use ferrisgit_domain::repository_profile::RepositoryFilesPort;
use ferrisgit_domain::repository_star::RepositoryStarStorePort;
use ferrisgit_domain::runner::{RunnerRepositoryPort, RunnerScopeSettingsPort};
use ferrisgit_domain::settings::{RepositorySettingsStorePort, SystemSettingsStorePort};
use ferrisgit_domain::storage_size::DirectorySizePort;
use ferrisgit_domain::tag::{TagCreatorPort, TagReaderPort};
use ferrisgit_domain::user::{PasswordHasherPort, TokenIssuerPort, UserRepositoryPort};
use ferrisgit_domain::webauthn::WebauthnCredentialPort;
use ferrisgit_domain::webhook::WebhookStorePort;
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use ferrisgit_domain::wiki::WikiStorePort;
use ferrisgit_domain::wiki::wiki_disk_path_for;
use ferrisgit_domain::wiki_page::{WikiReaderPort, WikiWriterPort};
use ferrisgit_infrastructure::argon2_hasher::Argon2PasswordHasher;
use ferrisgit_infrastructure::disk_space_health::FilesystemStorageHealthCheck;
use ferrisgit_infrastructure::docker_runner_executor::DockerRunnerExecutor;
use ferrisgit_infrastructure::git_apply_suggestion_executor::GitApplySuggestionExecutor;
use ferrisgit_infrastructure::git_backend::GitBackend;
use ferrisgit_infrastructure::git_branch_file_writer::GitBranchFileWriter;
use ferrisgit_infrastructure::git_merge_executor::GitMergeExecutor;
use ferrisgit_infrastructure::git_push_mirror::GitPushMirrorPusher;
use ferrisgit_infrastructure::git_tag_creator::GitTagCreator;
use ferrisgit_infrastructure::git_wiki_writer::GitWikiWriter;
use ferrisgit_infrastructure::gix_merge_request_reader::GixMergeRequestReader;
use ferrisgit_infrastructure::gix_pipeline_file_reader::GixPipelineFileReader;
use ferrisgit_infrastructure::gix_reader::GixRepositoryReader;
use ferrisgit_infrastructure::http_webhook_dispatcher::HttpWebhookDispatcher;
use ferrisgit_infrastructure::jwt_mfa_pending_token_issuer::JwtMfaPendingTokenIssuer;
use ferrisgit_infrastructure::jwt_token_issuer::JwtTokenIssuer;
use ferrisgit_infrastructure::kubernetes::discovery::detect_default_storage_class;
use ferrisgit_infrastructure::kubernetes::pod_executor::KubernetesPodExecutor;
use ferrisgit_infrastructure::kubernetes::unavailable::UnavailableKubernetesExecutor;
use ferrisgit_infrastructure::kubernetes::watcher::PodWatcher;
use ferrisgit_infrastructure::local_job_artifact_storage::LocalJobArtifactStorage;
use ferrisgit_infrastructure::local_job_report_storage::LocalJobReportStorage;
use ferrisgit_infrastructure::local_release_asset_storage::LocalReleaseAssetStorage;
use ferrisgit_infrastructure::postgres::access_token_repository::{
    PostgresAccessTokenRepository, PostgresDeviceAuthorizationStore,
};
use ferrisgit_infrastructure::postgres::api_token_repository::PostgresApiTokenRepository;
use ferrisgit_infrastructure::postgres::audit_log_store::PostgresAuditLogStore;
use ferrisgit_infrastructure::postgres::backup_code_store::PostgresBackupCodeStore;
use ferrisgit_infrastructure::postgres::event_publisher::PostgresEventPublisher;
use ferrisgit_infrastructure::postgres::finding_store::PostgresFindingStore;
use ferrisgit_infrastructure::postgres::group_store::PostgresGroupStore;
use ferrisgit_infrastructure::postgres::health_check::PostgresHealthCheck;
use ferrisgit_infrastructure::postgres::issue_store::PostgresIssueStore;
use ferrisgit_infrastructure::postgres::issue_type_store::PostgresIssueTypeStore;
use ferrisgit_infrastructure::postgres::job_artifact_store::PostgresJobArtifactStore;
use ferrisgit_infrastructure::postgres::job_containers_store::{
    PostgresDockerInJobsStore, PostgresJobCloneTokenStore,
};
use ferrisgit_infrastructure::postgres::job_log_retention_store::PostgresJobLogRetentionStore;
use ferrisgit_infrastructure::postgres::job_report_store::{
    PostgresJobReportStore, PostgresJobTokenStore,
};
use ferrisgit_infrastructure::postgres::job_store::PostgresJobStore;
use ferrisgit_infrastructure::postgres::label_store::PostgresLabelStore;
use ferrisgit_infrastructure::postgres::merge_request_event_store::PostgresMergeRequestEventStore;
use ferrisgit_infrastructure::postgres::merge_request_store::PostgresMergeRequestStore;
use ferrisgit_infrastructure::postgres::metrics_snapshot_store::PostgresMetricsSnapshotStore;
use ferrisgit_infrastructure::postgres::milestone_store::PostgresMilestoneStore;
use ferrisgit_infrastructure::postgres::notification_store::PostgresNotificationStore;
use ferrisgit_infrastructure::postgres::password_reset_store::PostgresPasswordResetStore;
use ferrisgit_infrastructure::postgres::pending_account_store::PostgresPendingAccountStore;
use ferrisgit_infrastructure::postgres::pipeline_schedule_store::PostgresPipelineScheduleStore;
use ferrisgit_infrastructure::postgres::pipeline_store::PostgresPipelineStore;
use ferrisgit_infrastructure::postgres::protected_branch_store::PostgresProtectedBranchStore;
use ferrisgit_infrastructure::postgres::public_catalog_store::PostgresPublicCatalogStore;
use ferrisgit_infrastructure::postgres::public_pages_settings_store::PostgresPublicPagesSettingsStore;
use ferrisgit_infrastructure::postgres::push_mirror_store::PostgresPushMirrorStore;
use ferrisgit_infrastructure::postgres::reaction_store::PostgresReactionStore;
use ferrisgit_infrastructure::postgres::registration_settings_store::PostgresRegistrationSettingsStore;
use ferrisgit_infrastructure::postgres::release_store::PostgresReleaseStore;
use ferrisgit_infrastructure::postgres::repository_collaborator_store::PostgresRepositoryCollaboratorStore;
use ferrisgit_infrastructure::postgres::repository_settings_store::PostgresRepositorySettingsStore;
use ferrisgit_infrastructure::postgres::repository_star_store::PostgresRepositoryStarStore;
use ferrisgit_infrastructure::postgres::repository_store::PostgresRepositoryStore;
use ferrisgit_infrastructure::postgres::runner_repository::PostgresRunnerRepository;
use ferrisgit_infrastructure::postgres::smtp_settings_store::PostgresSmtpSettingsStore;
use ferrisgit_infrastructure::postgres::system_settings_store::PostgresSystemSettingsStore;
use ferrisgit_infrastructure::postgres::totp_credential_store::PostgresTotpCredentialStore;
use ferrisgit_infrastructure::postgres::user_invitation_store::PostgresUserInvitationStore;
use ferrisgit_infrastructure::postgres::user_repository::PostgresUserRepository;
use ferrisgit_infrastructure::postgres::webauthn_credential_store::PostgresWebauthnCredentialStore;
use ferrisgit_infrastructure::postgres::webhook_store::PostgresWebhookStore;
use ferrisgit_infrastructure::postgres::wiki_store::PostgresWikiStore;
use ferrisgit_infrastructure::smtp_email_sender::SmtpEmailSender;
use sqlx::PgPool;

use crate::config::Config;

const ACCOUNT_CREATION_MAX_ATTEMPTS: u32 = 10;
const ACCOUNT_CREATION_WINDOW: std::time::Duration = std::time::Duration::from_secs(300);

/// Generous, a fleet of runners can register from one address, yet a short registration token can't be guessed.
const GIT_REFUSALS_MAX: u32 = 60;
const GIT_REFUSALS_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);
const RUNNER_REGISTRATION_MAX_ATTEMPTS: u32 = 30;
const RUNNER_REGISTRATION_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

const PASSKEY_START_MAX_ATTEMPTS: u32 = 30;
const PASSKEY_START_WINDOW: std::time::Duration = std::time::Duration::from_secs(300);

const PUBLIC_PAGES_MAX_REQUESTS: u32 = 120;
const PUBLIC_PAGES_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Clone)]
pub struct AppState {
    pub users: Arc<dyn UserRepositoryPort>,
    pub api_tokens: Arc<dyn ApiTokenRepositoryPort>,
    pub access_tokens: Arc<dyn AccessTokenRepositoryPort>,
    pub device_authorizations: Arc<dyn DeviceAuthorizationPort>,
    pub repositories: Arc<dyn RepositoryStorePort>,
    pub repository_collaborators: Arc<dyn RepositoryCollaboratorStorePort>,
    pub repository_stars: Arc<dyn RepositoryStarStorePort>,
    pub groups: Arc<dyn GroupStorePort>,
    pub group_membership: Arc<dyn GroupMembershipPort>,
    pub hasher: Arc<dyn PasswordHasherPort>,
    pub token_issuer: Arc<dyn TokenIssuerPort>,
    pub events: Arc<dyn EventPublisherPort>,
    pub audit_log: Arc<dyn AuditLogPort>,
    pub git_backend: Arc<GitBackend>,
    pub git_reader: Arc<GixRepositoryReader>,
    pub config: Arc<Config>,
    pub pipelines: Arc<dyn PipelineStorePort>,
    pub jobs: Arc<dyn JobStorePort>,
    pub job_log_retention: Arc<dyn JobLogRetentionPort>,
    pub runners: Arc<dyn RunnerRepositoryPort>,
    pub runner_scope_settings: Arc<dyn RunnerScopeSettingsPort>,
    pub pipeline_events: Arc<dyn PipelineEventPublisherPort>,
    pub system_settings: Arc<dyn SystemSettingsStorePort>,
    pub repository_settings: Arc<dyn RepositorySettingsStorePort>,
    pub smtp_settings: Arc<dyn SmtpSettingsPort>,
    pub mailer: Arc<Mailer>,
    pub job_execution: Arc<JobExecutionResolver>,
    pub pipeline_file_reader: Arc<dyn PipelineFileReaderPort>,
    /// Lists and reads a commit's files, for the pipeline editor to see what the repository is made of.
    pub repository_files: Arc<dyn RepositoryFilesPort>,
    /// Profiles already read, by commit. A commit never changes, so a kept profile never goes stale.
    pub repository_profiles: Arc<RepositoryProfileCache>,
    pub merge_requests: Arc<dyn MergeRequestStorePort>,
    pub merge_request_comments: Arc<dyn MergeRequestCommentPort>,
    pub merge_request_reviews: Arc<dyn MergeRequestReviewPort>,
    pub merge_request_events: Arc<dyn MergeRequestEventPort>,
    pub merge_request_activity: Arc<MergeRequestActivity>,
    pub notifications: Arc<dyn NotificationStorePort>,
    pub issues: Arc<dyn IssueStorePort>,
    pub issue_comments: Arc<dyn IssueCommentPort>,
    pub milestones: Arc<dyn MilestoneStorePort>,
    pub labels: Arc<dyn LabelStorePort>,
    pub issue_types: Arc<dyn IssueTypeStorePort>,
    pub reactions: Arc<dyn ReactionStorePort>,
    pub branch_reader: Arc<dyn BranchReaderPort>,
    /// The protected branch rules of each repository, and the check pushes and branch writes go through.
    pub protected_branches: Arc<ProtectedBranches>,
    pub diff_reader: Arc<dyn DiffReaderPort>,
    pub merge_executor: Arc<dyn MergeExecutorPort>,
    pub suggestion_executor: Arc<dyn ApplySuggestionExecutorPort>,
    pub branch_file_writer: Arc<dyn BranchFileWriterPort>,
    pub webhooks: Arc<dyn WebhookDispatcherPort>,
    pub webhook_store: Arc<dyn WebhookStorePort>,
    pub pipeline_schedules: Arc<dyn PipelineScheduleStorePort>,
    pub push_mirrors: Arc<dyn PushMirrorStorePort>,
    /// Pushes to the mirrors. Tests replace it with one that may push to a server on `127.0.0.1`.
    pub push_mirror_pusher: Arc<dyn PushMirrorPusherPort>,
    pub push_mirror_locks: Arc<MirrorLocks>,
    pub releases: Arc<dyn ReleaseStorePort>,
    pub tags: Arc<dyn TagReaderPort>,
    pub tag_creator: Arc<dyn TagCreatorPort>,
    pub release_asset_storage: Arc<dyn ReleaseAssetStoragePort>,
    pub job_artifacts: Arc<dyn JobArtifactStorePort>,
    pub job_artifact_storage: Arc<dyn JobArtifactStoragePort>,
    pub findings: Arc<dyn FindingStorePort>,
    pub job_reports: Arc<dyn JobReportStorePort>,
    pub job_report_storage: Arc<dyn JobReportStoragePort>,
    pub job_tokens: Arc<dyn JobTokenPort>,
    pub wikis: Arc<dyn WikiStorePort>,
    pub wiki_reader: Arc<dyn WikiReaderPort>,
    pub wiki_writer: Arc<dyn WikiWriterPort>,
    pub login_rate_limiter: Arc<LoginRateLimiter>,
    pub register_rate_limiter: Arc<LoginRateLimiter>,
    /// Shared by activate and reset-password: both redeem a token, so one budget caps a client's argon2 cost
    /// across the two.
    pub activation_rate_limiter: Arc<LoginRateLimiter>,
    pub runner_registration_limiter: Arc<LoginRateLimiter>,
    pub invitations: Arc<dyn UserInvitationPort>,
    pub password_resets: Arc<dyn PasswordResetPort>,
    pub registration_settings: Arc<dyn RegistrationSettingsPort>,
    /// The admin switch that gives every job a Docker daemon.
    pub docker_in_jobs: Arc<dyn DockerInJobsPort>,
    /// The tokens Kubernetes jobs clone their repository with.
    pub job_clone_tokens: Arc<dyn JobCloneTokenPort>,
    /// What a job needs from the server, whichever engine runs it.
    pub job_environments: Arc<JobEnvironments>,
    pub public_pages_settings: Arc<dyn PublicPagesSettingsPort>,
    pub public_catalog: Arc<dyn PublicCatalogPort>,
    /// One per-IP budget for all the anonymous `/api/public/*` routes.
    pub public_rate_limiter: Arc<LoginRateLimiter>,
    pub totp_credentials: Arc<dyn TotpCredentialPort>,
    pub passkey_credentials: Arc<dyn WebauthnCredentialPort>,
    /// Without a usable `PUBLIC_URL` the passkey routes answer 503 and TOTP keeps working.
    pub passkeys: Arc<PasskeyService>,
    pub passkey_start_limiter: Arc<LoginRateLimiter>,
    /// An anonymous caller creating rows, so per IP. A terminal needs one start per sign-in.
    pub device_start_limiter: Arc<LoginRateLimiter>,
    /// Doesn't publish security events or bump the epoch, the routes do.
    pub mfa: Arc<MfaService>,
    pub mfa_pending: Arc<dyn MfaPendingTokenPort>,
    /// Tokens that already finished a login or enrolment. Only a success spends one.
    pub mfa_spent_tokens: SingleUseTokens,
    pub first_setup_locks: Arc<FirstSetupLocks>,
    /// The second factor at sign-in.
    pub mfa_limiter: Arc<MfaRateLimiter>,
    /// The password or the second factor asked again of someone who is signed in. Apart from `mfa_limiter`: whoever only
    /// knows the password can't spend it.
    pub account_limiter: Arc<MfaRateLimiter>,
    /// Refused Git credentials, by address.
    pub git_refusal_limiter: Arc<LoginRateLimiter>,
    /// Tests only: nothing at runtime changes it, so production can't turn MFA off. Tests that aren't about MFA set
    /// it to false so login returns a plain session.
    pub mfa_enforced: bool,
    pub git_places: Arc<crate::routes::git_http::GitPlaces>,
    pub metrics_snapshots: Arc<dyn MetricsSnapshotRepositoryPort>,
    pub health_check: Arc<dyn HealthCheckPort>,
    pub storage_health: Arc<dyn StorageHealthCheckPort>,
    pub directory_size: Arc<dyn DirectorySizePort>,
    /// Detected at boot. Pre-fills `k8s_namespace` in the admin settings and is the fallback while it's unset.
    pub detected_k8s_namespace: Option<String>,
    /// Best-effort guess that only pre-fills `k8s_cache_storage_class`. Never a fallback: a wrong ReadWriteMany
    /// guess could quietly break caches.
    pub detected_k8s_default_storage_class: Option<String>,
    pub started_at: std::time::Instant,
    /// Built up front because the hourly timer in `main.rs` runs it outside any request.
    pub record_metrics_snapshot: Arc<RecordMetricsSnapshotUseCase>,
    pub purge_expired_job_logs: Arc<PurgeExpiredJobLogsUseCase>,
    pub pending_accounts: Arc<dyn PendingAccountPort>,
}

impl AppState {
    /// The clean-up of unactivated accounts, with the mailer the state has now. `main.rs` builds it once for the background
    /// task; it is not kept in the state because tests swap the mailer after the state is built.
    pub fn sweep_pending_accounts(&self) -> Arc<SweepPendingAccountsUseCase> {
        Arc::new(SweepPendingAccountsUseCase::new(
            self.pending_accounts.clone(),
            self.invitations.clone(),
            self.mailer.clone(),
            self.smtp_settings.clone(),
            self.config.public_url.clone(),
        ))
    }

    pub fn job_artifacts_use_case(&self) -> JobArtifactsUseCase {
        JobArtifactsUseCase {
            pipelines: self.pipelines.clone(),
            artifacts: self.job_artifacts.clone(),
            storage: self.job_artifact_storage.clone(),
            settings: self.system_settings.clone(),
        }
    }

    pub fn job_reports_use_case(&self) -> JobReportsUseCase {
        JobReportsUseCase {
            jobs: self.jobs.clone(),
            pipelines: self.pipelines.clone(),
            reports: self.job_reports.clone(),
            storage: self.job_report_storage.clone(),
            tokens: self.job_tokens.clone(),
            record_findings: RecordFindingsUseCase {
                pipelines: self.pipelines.clone(),
                merge_requests: self.merge_requests.clone(),
                findings: self.findings.clone(),
            },
        }
    }

    pub fn runners_use_case(&self) -> RunnersUseCase {
        RunnersUseCase {
            runners: self.runners.clone(),
            scope_settings: self.runner_scope_settings.clone(),
            jobs: self.jobs.clone(),
        }
    }

    pub fn push_mirrors_use_case(&self) -> PushMirrorsUseCase {
        PushMirrorsUseCase {
            mirrors: self.push_mirrors.clone(),
            pusher: self.push_mirror_pusher.clone(),
            locks: self.push_mirror_locks.clone(),
            repositories: self.repositories.clone(),
            branch_reader: self.branch_reader.clone(),
            tags: self.tags.clone(),
            releases: self.releases.clone(),
            users: self.users.clone(),
            collaborators: self.repository_collaborators.clone(),
            groups: self.groups.clone(),
            group_membership: self.group_membership.clone(),
            notifications: self.notifications.clone(),
            webhooks: self.webhooks.clone(),
        }
    }

    pub fn pipeline_schedules_use_case(&self) -> PipelineSchedulesUseCase {
        PipelineSchedulesUseCase::new(
            self.pipeline_schedules.clone(),
            self.repositories.clone(),
            self.branch_reader.clone(),
            self.repository_settings.clone(),
            self.protected_branches.clone(),
            self.create_pipeline(),
        )
    }

    /// Whether `repository` holds as much as the administrator lets one hold: its Git data, its wiki, its release files,
    /// and its jobs' artifacts and reports. Checked before something is added, so the last one can go past the limit.
    pub async fn is_repository_full(&self, repository: &Repository) -> Result<bool, DomainError> {
        let Some(limit) = self.system_settings.get().await?.max_repository_size_mb else {
            return Ok(false);
        };
        let git_backend = self.git_backend.clone();
        let folders = [
            repository.disk_path.clone(),
            wiki_disk_path_for(&repository.disk_path),
            format!("release-assets/{}", repository.id),
            format!("job-artifacts/{}", repository.id),
            format!("job-reports/{}", repository.id),
        ];
        let size = tokio::task::spawn_blocking(move || {
            // Most repositories don't have all of them.
            let sizes = folders
                .iter()
                .map(|folder| git_backend.directory_size(folder));
            sizes.map(Result::unwrap_or_default).sum::<u64>()
        })
        .await
        .map_err(|e| DomainError::Infrastructure(e.to_string()))?;
        Ok(size >= u64::try_from(limit).unwrap_or_default() * 1024 * 1024)
    }

    pub fn mentions(&self) -> NotifyMentionsUseCase {
        NotifyMentionsUseCase::new(
            self.repositories.clone(),
            self.users.clone(),
            self.notifications.clone(),
        )
    }

    pub fn create_pipeline(&self) -> CreatePipelineUseCase {
        CreatePipelineUseCase::new(
            self.repository_settings.clone(),
            self.system_settings.clone(),
            self.pipelines.clone(),
            self.jobs.clone(),
            self.pipeline_file_reader.clone(),
            self.pipeline_events.clone(),
            self.job_execution.clone(),
            self.repositories.clone(),
            self.users.clone(),
            self.notifications.clone(),
            self.webhooks.clone(),
            self.protected_branches.clone(),
        )
    }

    pub async fn new(pool: PgPool, config: Config) -> Self {
        let storage_root = PathBuf::from(&config.storage_root);
        let config = Arc::new(config);
        let started_at = std::time::Instant::now();
        let jobs: Arc<dyn JobStorePort> = Arc::new(PostgresJobStore::new(pool.clone()));
        let job_log_retention: Arc<dyn JobLogRetentionPort> =
            Arc::new(PostgresJobLogRetentionStore::new(pool.clone()));
        let pipelines: Arc<dyn PipelineStorePort> =
            Arc::new(PostgresPipelineStore::new(pool.clone()));
        let system_settings: Arc<dyn SystemSettingsStorePort> =
            Arc::new(PostgresSystemSettingsStore::new(pool.clone()));
        let pipeline_events: Arc<dyn PipelineEventPublisherPort> =
            Arc::new(PostgresEventPublisher::new(pool.clone()));
        let repositories: Arc<dyn RepositoryStorePort> =
            Arc::new(PostgresRepositoryStore::new(pool.clone()));
        let users: Arc<dyn UserRepositoryPort> =
            Arc::new(PostgresUserRepository::new(pool.clone()));
        let issue_store = Arc::new(PostgresIssueStore::new(pool.clone()));
        let issues: Arc<dyn IssueStorePort> = issue_store.clone();
        let issue_comments: Arc<dyn IssueCommentPort> = issue_store;
        let milestones: Arc<dyn MilestoneStorePort> =
            Arc::new(PostgresMilestoneStore::new(pool.clone()));
        let reactions: Arc<dyn ReactionStorePort> =
            Arc::new(PostgresReactionStore::new(pool.clone()));
        let issue_types: Arc<dyn IssueTypeStorePort> =
            Arc::new(PostgresIssueTypeStore::new(pool.clone()));
        let labels: Arc<dyn LabelStorePort> = Arc::new(PostgresLabelStore::new(pool.clone()));
        let group_store = Arc::new(PostgresGroupStore::new(pool.clone()));
        let groups: Arc<dyn GroupStorePort> = group_store.clone();
        let group_membership: Arc<dyn GroupMembershipPort> = group_store;
        let secret_encryptor = Arc::new(config.secret_encryptor());
        let hasher: Arc<dyn PasswordHasherPort> = Arc::new(Argon2PasswordHasher::new());
        let mfa_pending: Arc<dyn MfaPendingTokenPort> =
            Arc::new(JwtMfaPendingTokenIssuer::new(config.jwt_secret.clone()));
        let totp_credentials: Arc<dyn TotpCredentialPort> = Arc::new(
            PostgresTotpCredentialStore::new(pool.clone(), secret_encryptor.clone()),
        );
        let passkey_credentials: Arc<dyn WebauthnCredentialPort> =
            Arc::new(PostgresWebauthnCredentialStore::new(pool.clone()));
        let mfa = Arc::new(MfaService::new(
            totp_credentials.clone(),
            Arc::new(PostgresBackupCodeStore::new(pool.clone())),
            users.clone(),
            hasher.clone(),
            passkey_credentials.clone(),
        ));
        // `None` (with a warning) when the public URL can't carry passkeys.
        let passkeys = Arc::new(PasskeyService::new(
            build_webauthn(&config.public_url).map(Arc::new),
            passkey_credentials.clone(),
            Arc::new(PasskeyCeremonies::new()),
            users.clone(),
        ));
        let smtp_settings: Arc<dyn SmtpSettingsPort> = Arc::new(PostgresSmtpSettingsStore::new(
            pool.clone(),
            secret_encryptor.clone(),
        ));
        let mailer = Arc::new(Mailer::new(Arc::new(SmtpEmailSender::new(
            smtp_settings.clone(),
        ))));
        let webhook_store: Arc<dyn WebhookStorePort> = Arc::new(PostgresWebhookStore::new(
            pool.clone(),
            secret_encryptor.clone(),
        ));
        let webhooks: Arc<dyn WebhookDispatcherPort> =
            Arc::new(HttpWebhookDispatcher::new(webhook_store.clone()));

        let docker_executor: Arc<dyn JobExecutionPort> =
            Arc::new(DockerRunnerExecutor::new(jobs.clone()));

        let repository_settings: Arc<dyn RepositorySettingsStorePort> = Arc::new(
            PostgresRepositorySettingsStore::new(pool.clone(), secret_encryptor.clone()),
        );
        let docker_in_jobs: Arc<dyn DockerInJobsPort> =
            Arc::new(PostgresDockerInJobsStore::new(pool.clone()));
        let job_clone_tokens: Arc<dyn JobCloneTokenPort> =
            Arc::new(PostgresJobCloneTokenStore::new(pool.clone()));
        let repository_collaborators: Arc<dyn RepositoryCollaboratorStorePort> =
            Arc::new(PostgresRepositoryCollaboratorStore::new(pool.clone()));
        let protected_branches = Arc::new(ProtectedBranches::new(
            Arc::new(PostgresProtectedBranchStore::new(pool.clone())),
            repository_collaborators.clone(),
            groups.clone(),
            group_membership.clone(),
        ));
        let notifications: Arc<dyn NotificationStorePort> =
            Arc::new(ReadersOnlyNotifications::new(
                Arc::new(PostgresNotificationStore::new(pool.clone())),
                repositories.clone(),
                protected_branches.clone(),
            ));
        let job_tokens: Arc<dyn JobTokenPort> = Arc::new(PostgresJobTokenStore::new(pool.clone()));
        let job_environments = Arc::new(JobEnvironments::new(
            pipelines.clone(),
            jobs.clone(),
            repositories.clone(),
            users.clone(),
            groups.clone(),
            repository_settings.clone(),
            docker_in_jobs.clone(),
            job_clone_tokens.clone(),
            job_tokens.clone(),
            Arc::new(PostgresMergeRequestStore::new(pool.clone())),
            Arc::new(PostgresProtectedBranchStore::new(pool.clone())),
            repository_collaborators.clone(),
            group_membership.clone(),
            config.public_url.clone(),
        ));

        // Not `kube::Client::try_default()`: we want the inferred config too, for its default namespace.
        let kubernetes_config = kube::Config::infer().await.ok();
        let kubernetes_client = kubernetes_config
            .as_ref()
            .and_then(|cfg| kube::Client::try_from(cfg.clone()).ok());
        let detected_k8s_namespace = kubernetes_config
            .as_ref()
            .map(|cfg| cfg.default_namespace.clone());
        let default_k8s_namespace = detected_k8s_namespace
            .clone()
            .unwrap_or_else(|| "ferrisgit-jobs".to_string());
        let detected_k8s_default_storage_class = match &kubernetes_client {
            Some(client) => detect_default_storage_class(client).await,
            None => None,
        };
        let kubernetes_executor: Arc<dyn JobExecutionPort> = match &kubernetes_client {
            Some(client) => Arc::new(
                KubernetesPodExecutor::new(
                    client.clone(),
                    pipelines.clone(),
                    jobs.clone(),
                    system_settings.clone(),
                    pipeline_events.clone(),
                    job_environments.clone(),
                    default_k8s_namespace.clone(),
                    config.job_server_url.clone(),
                )
                .with_limits(config.job_pod_limits.clone()),
            ),
            None => {
                // infer() never checks connectivity, so this just means no config was found.
                tracing::warn!(
                    "no Kubernetes configuration found at startup; the Kubernetes execution engine will explicitly fail if selected"
                );
                Arc::new(UnavailableKubernetesExecutor)
            }
        };
        let job_execution = Arc::new(JobExecutionResolver::new(
            docker_executor,
            kubernetes_executor,
        ));

        if let Some(client) = kubernetes_client {
            // Read once: the watcher won't notice a later change to k8s_namespace.
            let namespace = system_settings
                .get()
                .await
                .ok()
                .and_then(|s| s.k8s_namespace)
                .unwrap_or_else(|| default_k8s_namespace.clone());
            let report = Arc::new(ReportJobResultUseCase::new(
                jobs.clone(),
                pipelines.clone(),
                pipeline_events.clone(),
                job_execution.clone(),
            ));
            let watcher = Arc::new(PodWatcher::new(
                client,
                namespace,
                report,
                jobs.clone(),
                pipelines.clone(),
                repositories.clone(),
                users.clone(),
                notifications.clone(),
                webhooks.clone(),
                job_environments.clone(),
            ));
            tokio::spawn(async move { watcher.run().await });
        }

        let merge_request_reader = Arc::new(GixMergeRequestReader::new(storage_root.clone()));
        let merge_request_store = Arc::new(PostgresMergeRequestStore::new(pool.clone()));
        let merge_request_events: Arc<dyn MergeRequestEventPort> =
            Arc::new(PostgresMergeRequestEventStore::new(pool.clone()));
        let merge_request_activity =
            Arc::new(MergeRequestActivity::new(merge_request_events.clone()));

        let releases: Arc<dyn ReleaseStorePort> = Arc::new(PostgresReleaseStore::new(pool.clone()));
        let tag_creator: Arc<dyn TagCreatorPort> =
            Arc::new(GitTagCreator::new(storage_root.clone()));
        let wikis: Arc<dyn WikiStorePort> = Arc::new(PostgresWikiStore::new(pool.clone()));
        let wiki_writer: Arc<dyn WikiWriterPort> =
            Arc::new(GitWikiWriter::new(storage_root.clone()));
        let release_asset_storage: Arc<dyn ReleaseAssetStoragePort> =
            Arc::new(LocalReleaseAssetStorage::new(storage_root.clone()));

        let metrics_snapshots: Arc<dyn MetricsSnapshotRepositoryPort> =
            Arc::new(PostgresMetricsSnapshotStore::new(pool.clone()));
        let health_check: Arc<dyn HealthCheckPort> =
            Arc::new(PostgresHealthCheck::new(pool.clone()));
        let storage_health: Arc<dyn StorageHealthCheckPort> =
            Arc::new(FilesystemStorageHealthCheck::new(storage_root.clone()));
        let git_backend = Arc::new(GitBackend::new(storage_root.clone()));
        let directory_size: Arc<dyn DirectorySizePort> = git_backend.clone();
        let record_metrics_snapshot = Arc::new(RecordMetricsSnapshotUseCase::new(
            repositories.clone(),
            users.clone(),
            directory_size.clone(),
            metrics_snapshots.clone(),
        ));

        let purge_expired_job_logs = Arc::new(PurgeExpiredJobLogsUseCase::new(
            system_settings.clone(),
            job_log_retention.clone(),
        ));

        let runners = Arc::new(PostgresRunnerRepository::new(pool.clone()));

        Self {
            users,
            api_tokens: Arc::new(PostgresApiTokenRepository::new(pool.clone())),
            access_tokens: Arc::new(PostgresAccessTokenRepository::new(pool.clone())),
            device_authorizations: Arc::new(PostgresDeviceAuthorizationStore::new(pool.clone())),
            repositories,
            repository_collaborators,
            repository_stars: Arc::new(PostgresRepositoryStarStore::new(pool.clone())),
            groups,
            group_membership,
            hasher,
            token_issuer: Arc::new(JwtTokenIssuer::new(config.jwt_secret.clone())),
            events: Arc::new(PostgresEventPublisher::new(pool.clone())),
            audit_log: Arc::new(PostgresAuditLogStore::new(pool.clone())),
            git_backend,
            git_reader: Arc::new(GixRepositoryReader),
            pipelines,
            jobs: jobs.clone(),
            job_log_retention,
            runners: runners.clone(),
            runner_scope_settings: runners,
            pipeline_events,
            system_settings,
            repository_settings,
            smtp_settings,
            mailer,
            job_execution,
            pipeline_file_reader: Arc::new(GixPipelineFileReader::new(storage_root.clone())),
            repository_files: Arc::new(GixPipelineFileReader::new(storage_root.clone())),
            repository_profiles: Arc::new(RepositoryProfileCache::new(PROFILE_CACHE_CAPACITY)),
            merge_requests: merge_request_store.clone(),
            merge_request_comments: merge_request_store.clone(),
            merge_request_reviews: merge_request_store,
            merge_request_events,
            merge_request_activity,
            notifications,
            issues,
            issue_comments,
            milestones,
            labels,
            issue_types,
            reactions,
            branch_reader: merge_request_reader.clone(),
            protected_branches,
            diff_reader: merge_request_reader.clone(),
            merge_executor: Arc::new(GitMergeExecutor::new(storage_root.clone())),
            suggestion_executor: Arc::new(GitApplySuggestionExecutor::new(storage_root.clone())),
            branch_file_writer: Arc::new(GitBranchFileWriter::new(storage_root.clone())),
            webhooks,
            webhook_store,
            pipeline_schedules: Arc::new(PostgresPipelineScheduleStore::new(pool.clone())),
            push_mirrors: Arc::new(PostgresPushMirrorStore::new(
                pool.clone(),
                secret_encryptor.clone(),
            )),
            push_mirror_pusher: Arc::new(GitPushMirrorPusher::new(storage_root.clone())),
            push_mirror_locks: Arc::new(MirrorLocks::default()),
            releases,
            tags: merge_request_reader.clone(),
            tag_creator,
            release_asset_storage,
            job_artifacts: Arc::new(PostgresJobArtifactStore::new(pool.clone())),
            job_artifact_storage: Arc::new(LocalJobArtifactStorage::new(storage_root.clone())),
            findings: Arc::new(PostgresFindingStore::new(pool.clone())),
            job_reports: Arc::new(PostgresJobReportStore::new(pool.clone())),
            job_report_storage: Arc::new(LocalJobReportStorage::new(storage_root.clone())),
            job_tokens,
            wikis,
            wiki_reader: merge_request_reader,
            wiki_writer,
            config,
            login_rate_limiter: Arc::new(LoginRateLimiter::default()),
            register_rate_limiter: Arc::new(LoginRateLimiter::with_limits(
                ACCOUNT_CREATION_MAX_ATTEMPTS,
                ACCOUNT_CREATION_WINDOW,
            )),
            activation_rate_limiter: Arc::new(LoginRateLimiter::with_limits(
                ACCOUNT_CREATION_MAX_ATTEMPTS,
                ACCOUNT_CREATION_WINDOW,
            )),
            runner_registration_limiter: Arc::new(LoginRateLimiter::with_limits(
                RUNNER_REGISTRATION_MAX_ATTEMPTS,
                RUNNER_REGISTRATION_WINDOW,
            )),
            invitations: Arc::new(PostgresUserInvitationStore::new(pool.clone())),
            password_resets: Arc::new(PostgresPasswordResetStore::new(pool.clone())),
            registration_settings: Arc::new(PostgresRegistrationSettingsStore::new(pool.clone())),
            docker_in_jobs,
            job_clone_tokens,
            job_environments,
            public_pages_settings: Arc::new(PostgresPublicPagesSettingsStore::new(pool.clone())),
            public_catalog: Arc::new(PostgresPublicCatalogStore::new(pool.clone())),
            public_rate_limiter: Arc::new(LoginRateLimiter::with_limits(
                PUBLIC_PAGES_MAX_REQUESTS,
                PUBLIC_PAGES_WINDOW,
            )),
            totp_credentials,
            passkey_credentials,
            passkeys,
            passkey_start_limiter: Arc::new(LoginRateLimiter::with_limits(
                PASSKEY_START_MAX_ATTEMPTS,
                PASSKEY_START_WINDOW,
            )),
            device_start_limiter: Arc::new(LoginRateLimiter::with_limits(
                PASSKEY_START_MAX_ATTEMPTS,
                PASSKEY_START_WINDOW,
            )),
            mfa,
            mfa_pending,
            mfa_spent_tokens: SingleUseTokens::new(std::time::Duration::from_secs(600)),
            first_setup_locks: Arc::new(FirstSetupLocks::default()),
            mfa_limiter: Arc::new(MfaRateLimiter::default()),
            account_limiter: Arc::new(MfaRateLimiter::default()),
            git_refusal_limiter: Arc::new(LoginRateLimiter::with_limits(
                GIT_REFUSALS_MAX,
                GIT_REFUSALS_WINDOW,
            )),
            mfa_enforced: true,
            git_places: Arc::default(),
            metrics_snapshots,
            health_check,
            storage_health,
            directory_size,
            detected_k8s_namespace,
            detected_k8s_default_storage_class,
            started_at,
            record_metrics_snapshot,
            purge_expired_job_logs,
            pending_accounts: Arc::new(PostgresPendingAccountStore::new(pool.clone())),
        }
    }
}
