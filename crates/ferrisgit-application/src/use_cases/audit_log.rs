use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, Utc};
use ferrisgit_domain::audit::{AuditEntry, AuditFilter, AuditLogPort, AuditUser, SecurityEvent};
use ferrisgit_domain::error::DomainError;

use crate::account_rules::is_placeholder_username;
use crate::use_cases::public_pages::bounded_number;

const MAX_QUERY_CHARS: usize = 100;
const DEFAULT_PER_PAGE: u32 = 50;
const MAX_PER_PAGE: u32 = 100;
const MAX_PAGE: u32 = 1_000_000;
/// Entries read at a time by the export, which goes through the whole log without holding it in memory.
const EXPORT_BATCH: i64 = 1000;

pub const CSV_HEADER: &str = "id,occurred_at,event_type,actor,actor_id,user,user_id,typed_username,repositories,token_id\r\n";

/// The filters as they come in the address.
#[derive(Debug, Clone, Default)]
pub struct RawAuditFilter {
    pub q: Option<String>,
    /// Comma-separated.
    pub types: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditLogPage {
    pub entries: Vec<AuditEntry>,
    pub total: i64,
    pub page: u32,
    pub per_page: u32,
}

pub struct AuditLogUseCase {
    log: Arc<dyn AuditLogPort>,
}

impl AuditLogUseCase {
    pub fn new(log: Arc<dyn AuditLogPort>) -> Self {
        Self { log }
    }

    pub async fn page(
        &self,
        filter: RawAuditFilter,
        page: Option<String>,
        per_page: Option<String>,
    ) -> Result<AuditLogPage, DomainError> {
        let filter = parse_filter(filter)?;
        let page = bounded_number("page", page, 1, MAX_PAGE)?;
        let per_page = bounded_number("perPage", per_page, DEFAULT_PER_PAGE, MAX_PER_PAGE)?;
        let total = self.log.count(&filter).await?;
        let offset = i64::from(page - 1) * i64::from(per_page);
        let entries = self
            .log
            .list(&filter, None, offset, i64::from(per_page))
            .await?;
        Ok(AuditLogPage {
            entries: entries.into_iter().map(without_placeholders).collect(),
            total,
            page,
            per_page,
        })
    }

    /// The next lines of the export, older than `before`, and where to go on from. `None` once the log is through.
    pub async fn csv_batch(
        &self,
        filter: &AuditFilter,
        before: Option<i64>,
    ) -> Result<Option<(String, i64)>, DomainError> {
        let entries = self.log.list(filter, before, 0, EXPORT_BATCH).await?;
        let Some(last) = entries.last().map(|entry| entry.id) else {
            return Ok(None);
        };
        let lines = entries
            .into_iter()
            .map(|entry| csv_line(&without_placeholders(entry)))
            .collect();
        Ok(Some((lines, last)))
    }
}

/// An invitee has no name yet: the one the server holds until then means nothing to anyone.
fn without_placeholders(mut entry: AuditEntry) -> AuditEntry {
    for user in [&mut entry.actor, &mut entry.user].into_iter().flatten() {
        user.username = user
            .username
            .take()
            .filter(|name| !is_placeholder_username(name));
    }
    entry
}

pub fn parse_filter(raw: RawAuditFilter) -> Result<AuditFilter, DomainError> {
    let text = raw
        .q
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    if text
        .as_ref()
        .is_some_and(|q| q.chars().count() > MAX_QUERY_CHARS)
    {
        return Err(DomainError::Validation(format!(
            "q must not exceed {MAX_QUERY_CHARS} characters"
        )));
    }
    let event_types: Vec<String> = raw
        .types
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    if let Some(unknown) = event_types
        .iter()
        .find(|name| !SecurityEvent::EVENT_TYPES.contains(&name.as_str()))
    {
        return Err(DomainError::Validation(format!(
            "unknown event type: {unknown}"
        )));
    }
    Ok(AuditFilter {
        text,
        event_types,
        from: instant("from", raw.from)?,
        to: instant("to", raw.to)?,
    })
}

fn instant(name: &str, raw: Option<String>) -> Result<Option<DateTime<Utc>>, DomainError> {
    raw.filter(|value| !value.is_empty())
        .map(|value| {
            DateTime::parse_from_rfc3339(&value)
                .map(|date| date.with_timezone(&Utc))
                .map_err(|_| {
                    DomainError::Validation(format!(
                        "{name} must be a date and time such as 2026-01-31T00:00:00Z"
                    ))
                })
        })
        .transpose()
}

fn csv_line(entry: &AuditEntry) -> String {
    let id = |user: &Option<AuditUser>| {
        user.as_ref()
            .map(|user| user.id.to_string())
            .unwrap_or_default()
    };
    let name = |user: &Option<AuditUser>| {
        user.as_ref()
            .and_then(|user| user.username.clone())
            .unwrap_or_default()
    };
    let fields = [
        entry.id.to_string(),
        entry
            .occurred_at
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        entry.event_type.clone(),
        name(&entry.actor),
        id(&entry.actor),
        name(&entry.user),
        id(&entry.user),
        entry.typed_username.clone().unwrap_or_default(),
        entry.repositories.join(" "),
        entry.token_id.map(|id| id.to_string()).unwrap_or_default(),
    ];
    let mut line = fields
        .iter()
        .map(|field| csv_field(field))
        .collect::<Vec<_>>()
        .join(",");
    line.push_str("\r\n");
    line
}

/// Anyone can type `=HYPERLINK(…)` as a username on the sign-in page, and a spreadsheet would run it: a leading quote
/// makes it text.
fn csv_field(value: &str) -> String {
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if guarded.contains(['"', ',', ';', '\n', '\r', '\t']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use uuid::Uuid;

    fn entry(id: i64) -> AuditEntry {
        AuditEntry {
            id,
            occurred_at: "2026-01-31T10:20:30.5Z".parse().unwrap(),
            event_type: "LoginFailed".to_string(),
            actor: None,
            user: None,
            typed_username: Some("mallory".to_string()),
            repositories: vec![],
            token_id: None,
        }
    }

    /// Entries `1..=n`, whatever the filter.
    struct FakeLog(i64);

    #[async_trait]
    impl AuditLogPort for FakeLog {
        async fn count(&self, _filter: &AuditFilter) -> Result<i64, DomainError> {
            Ok(self.0)
        }

        async fn list(
            &self,
            _filter: &AuditFilter,
            before: Option<i64>,
            offset: i64,
            limit: i64,
        ) -> Result<Vec<AuditEntry>, DomainError> {
            Ok((1..=self.0)
                .rev()
                .filter(|id| before.is_none_or(|before| *id < before))
                .skip(offset as usize)
                .take(limit as usize)
                .map(entry)
                .collect())
        }

        async fn purge_refusals(&self, _before: DateTime<Utc>) -> Result<u64, DomainError> {
            unimplemented!()
        }
    }

    fn message<T: std::fmt::Debug>(result: Result<T, DomainError>) -> String {
        match result {
            Err(DomainError::Validation(message)) => message,
            other => panic!("expected Validation, got {other:?}"),
        }
    }

    #[test]
    fn empty_filters_keep_everything() {
        let blank = Some(" ".to_string());
        let filter = parse_filter(RawAuditFilter {
            q: blank.clone(),
            types: blank,
            from: Some(String::new()),
            to: None,
        });
        assert_eq!(filter.unwrap(), AuditFilter::default());
    }

    #[test]
    fn filters_are_read_and_wrong_ones_refused() {
        let filter = parse_filter(RawAuditFilter {
            q: Some(" alice ".to_string()),
            types: Some("LoginFailed, MfaDisabled".to_string()),
            from: Some("2026-01-31T00:00:00+01:00".to_string()),
            to: None,
        })
        .unwrap();
        assert_eq!(filter.text.as_deref(), Some("alice"));
        assert_eq!(filter.event_types, ["LoginFailed", "MfaDisabled"]);
        assert_eq!(filter.from, Some("2026-01-30T23:00:00Z".parse().unwrap()));

        let types = |types: &str| RawAuditFilter {
            types: Some(types.to_string()),
            ..RawAuditFilter::default()
        };
        assert_eq!(
            message(parse_filter(types("LoginFailed,Nope"))),
            "unknown event type: Nope"
        );
        let to = RawAuditFilter {
            to: Some("yesterday".to_string()),
            ..RawAuditFilter::default()
        };
        assert_eq!(
            message(parse_filter(to)),
            "to must be a date and time such as 2026-01-31T00:00:00Z"
        );
        let long = RawAuditFilter {
            q: Some("a".repeat(MAX_QUERY_CHARS + 1)),
            ..RawAuditFilter::default()
        };
        assert_eq!(
            message(parse_filter(long)),
            "q must not exceed 100 characters"
        );
    }

    #[tokio::test]
    async fn a_page_says_where_it_is() {
        let log = AuditLogUseCase::new(Arc::new(FakeLog(5)));
        let page = log
            .page(
                RawAuditFilter::default(),
                Some("2".to_string()),
                Some("2".to_string()),
            )
            .await
            .unwrap();
        assert_eq!(
            page.entries.iter().map(|e| e.id).collect::<Vec<_>>(),
            [3, 2]
        );
        assert_eq!((page.total, page.page, page.per_page), (5, 2, 2));
        let refused = log
            .page(RawAuditFilter::default(), None, Some("101".to_string()))
            .await;
        assert_eq!(
            message(refused),
            "perPage must be a number between 1 and 100"
        );
    }

    #[tokio::test]
    async fn the_export_goes_through_every_entry_once() {
        let log = AuditLogUseCase::new(Arc::new(FakeLog(2 * EXPORT_BATCH + 1)));
        let (mut before, mut ids) = (None, Vec::new());
        while let Some((lines, last)) = log
            .csv_batch(&AuditFilter::default(), before)
            .await
            .unwrap()
        {
            ids.extend(
                lines
                    .lines()
                    .map(|line| line.split(',').next().unwrap().parse::<i64>().unwrap()),
            );
            before = Some(last);
        }
        assert_eq!(ids, (1..=2 * EXPORT_BATCH + 1).rev().collect::<Vec<_>>());
    }

    #[test]
    fn a_csv_line_has_one_field_per_column() {
        let user = AuditUser {
            id: Uuid::nil(),
            username: Some("alice".to_string()),
            deleted: false,
        };
        let line = csv_line(&AuditEntry {
            actor: Some(user.clone()),
            user: Some(user),
            repositories: vec!["a".to_string(), "b".to_string()],
            ..entry(7)
        });
        let nil = Uuid::nil();
        assert_eq!(
            line,
            format!(
                "7,2026-01-31T10:20:30.500Z,LoginFailed,alice,{nil},alice,{nil},mallory,a b,\r\n"
            )
        );
        assert_eq!(line.matches(',').count(), CSV_HEADER.matches(',').count());
    }

    #[test]
    fn a_typed_name_can_neither_break_the_file_nor_run_as_a_formula() {
        for (typed, expected) in [
            ("alice", "alice"),
            ("a,b", "\"a,b\""),
            ("say \"hi\"", "\"say \"\"hi\"\"\""),
            ("a\nb", "\"a\nb\""),
            ("=1+1", "'=1+1"),
            ("@SUM(A1)", "'@SUM(A1)"),
            ("+1", "'+1"),
            ("-1", "'-1"),
            ("\t=1", "\"'\t=1\""),
            (
                "=HYPERLINK(\"http://x\",\"y\")",
                "\"'=HYPERLINK(\"\"http://x\"\",\"\"y\"\")\"",
            ),
        ] {
            assert_eq!(csv_field(typed), expected, "{typed:?}");
        }
    }

    #[test]
    fn an_invitee_has_no_name_in_the_log() {
        let placeholder = crate::account_rules::placeholder_username();
        let shown = without_placeholders(AuditEntry {
            user: Some(AuditUser {
                id: Uuid::nil(),
                username: Some(placeholder),
                deleted: false,
            }),
            ..entry(1)
        });
        assert_eq!(shown.user.unwrap().username, None);
    }
}
