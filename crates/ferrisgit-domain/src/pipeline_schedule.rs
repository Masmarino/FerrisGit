//! Pipelines that start on their own, at the times of a cron expression, on a branch of the repository.

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Tz;
use croner::Cron;
use croner::parser::{CronParser, Seconds, Year};
use uuid::Uuid;

use crate::error::DomainError;

/// The shortest time between two runs of a schedule: a schedule keeps runners busy for everyone.
pub const MIN_INTERVAL_MINUTES: i64 = 5;
/// The most schedules a repository can have.
pub const MAX_SCHEDULES_PER_REPOSITORY: usize = 20;
/// The longest description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 255;

/// How many runs ahead [`CronSchedule::parse`] looks for two that come too close together.
const RUNS_CHECKED: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct PipelineSchedule {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub description: String,
    /// Five fields: minute, hour, day of month, month, day of week.
    pub cron: String,
    /// An IANA name, such as `Europe/Paris`, in which the cron expression is read.
    pub timezone: String,
    pub branch: String,
    /// The workflow it starts, by key. `None` for the main pipeline file.
    pub workflow: Option<String>,
    /// Given to the jobs, as the variables of a pipeline run by hand: the inputs of a workflow that declares some.
    pub variables: BTreeMap<String, String>,
    pub active: bool,
    /// Whose rights the pipelines run with: the last person to save the schedule. `None` once that account is gone.
    pub owner_id: Option<Uuid>,
    /// `None` while the schedule is paused, or when its expression no longer matches any time.
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_run_at: Option<DateTime<Utc>>,
    /// Why the last run started no pipeline. Cleared by the next one that does.
    pub last_error: Option<String>,
    pub last_pipeline_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What a schedule is set to, on creation or on update. The owner is whoever saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineScheduleFields {
    pub description: String,
    pub cron: String,
    pub timezone: String,
    pub branch: String,
    pub workflow: Option<String>,
    pub variables: BTreeMap<String, String>,
    pub active: bool,
    pub owner_id: Uuid,
    pub next_run_at: Option<DateTime<Utc>>,
}

/// A cron expression read in a time zone.
#[derive(Debug, Clone)]
pub struct CronSchedule {
    cron: Cron,
    timezone: Tz,
}

impl CronSchedule {
    /// Reads a standard five-field expression (`*`, lists, ranges, steps, month and day names, `L`, `W`, `#`) in an IANA
    /// time zone. Refused, with the end of a sentence about it: another number of fields, an expression that never
    /// matches, and one that runs twice within [`MIN_INTERVAL_MINUTES`].
    pub fn parse(expression: &str, timezone: &str) -> Result<Self, String> {
        let fields = expression.split_whitespace().count();
        if fields != 5 {
            return Err(format!(
                "a cron expression has 5 fields (minute, hour, day of month, month, day of week), not {fields}"
            ));
        }
        let cron = CronParser::builder()
            .seconds(Seconds::Disallowed)
            .year(Year::Disallowed)
            .build()
            .parse(expression.trim())
            .map_err(|e| format!("invalid cron expression: {e}"))?;
        let timezone =
            Tz::from_str(timezone).map_err(|_| format!("unknown time zone '{timezone}'"))?;
        let schedule = Self { cron, timezone };
        schedule.check_interval()?;
        Ok(schedule)
    }

    /// The first time strictly after `after`, if the expression still matches one.
    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let local = after.with_timezone(&self.timezone);
        self.cron
            .find_next_occurrence(&local, false)
            .ok()
            .map(|next| next.with_timezone(&Utc))
    }

    /// Looks at the runs that follow a fixed date, so the answer doesn't depend on the day the expression is saved.
    fn check_interval(&self) -> Result<(), String> {
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let mut previous = self
            .next_after(start)
            .ok_or_else(|| "the cron expression never matches a date".to_string())?;
        for _ in 1..RUNS_CHECKED {
            let Some(next) = self.next_after(previous) else {
                break;
            };
            if (next - previous).num_minutes() < MIN_INTERVAL_MINUTES {
                return Err(format!(
                    "a schedule runs at most once every {MIN_INTERVAL_MINUTES} minutes"
                ));
            }
            previous = next;
        }
        Ok(())
    }
}

#[async_trait]
pub trait PipelineScheduleStorePort: Send + Sync {
    /// The schedules of a repository, oldest first.
    async fn list(&self, repository_id: Uuid) -> Result<Vec<PipelineSchedule>, DomainError>;
    async fn find(&self, id: Uuid) -> Result<Option<PipelineSchedule>, DomainError>;
    async fn create(
        &self,
        repository_id: Uuid,
        fields: PipelineScheduleFields,
    ) -> Result<PipelineSchedule, DomainError>;
    async fn update(
        &self,
        id: Uuid,
        fields: PipelineScheduleFields,
    ) -> Result<Option<PipelineSchedule>, DomainError>;
    async fn delete(&self, id: Uuid) -> Result<bool, DomainError>;
    /// Takes up to `limit` active schedules whose time has come, and moves each to its first time after `now`, all in
    /// one transaction that other servers skip: each due time is taken by one server, once. However long the server
    /// was stopped, a schedule is taken once, not once per time it missed.
    async fn claim_due(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<PipelineSchedule>, DomainError>;
    /// What a run of the schedule gave: its pipeline, or why there was none.
    async fn record_run(
        &self,
        id: Uuid,
        at: DateTime<Utc>,
        outcome: Result<Uuid, String>,
    ) -> Result<(), DomainError>;
    /// The descriptions of these schedules, for the pipelines they started.
    async fn descriptions(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, String>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339).unwrap().to_utc()
    }

    #[test]
    fn finds_the_next_time_in_the_schedule_time_zone() {
        let nightly = CronSchedule::parse("30 2 * * *", "Europe/Paris").unwrap();

        // 02:30 in Paris is 01:30 UTC in winter and 00:30 UTC in summer.
        assert_eq!(
            nightly.next_after(at("2026-01-10T12:00:00Z")),
            Some(at("2026-01-11T01:30:00Z"))
        );
        assert_eq!(
            nightly.next_after(at("2026-07-10T12:00:00Z")),
            Some(at("2026-07-11T00:30:00Z"))
        );
        assert_eq!(
            CronSchedule::parse("0 6 * * MON-FRI", "UTC")
                .unwrap()
                .next_after(at("2026-01-09T07:00:00Z")),
            Some(at("2026-01-12T06:00:00Z")),
            "Friday after 6:00 waits for Monday"
        );
    }

    #[test]
    fn the_next_time_is_strictly_after() {
        let hourly = CronSchedule::parse("0 * * * *", "UTC").unwrap();
        assert_eq!(
            hourly.next_after(at("2026-01-01T10:00:00Z")),
            Some(at("2026-01-01T11:00:00Z"))
        );
    }

    #[test]
    fn refuses_what_isnt_a_five_field_expression() {
        for (expression, part) in [
            ("0 2 * *", "5 fields"),
            ("0 0 2 * * *", "not 6"),
            ("", "not 0"),
            ("61 2 * * *", "invalid cron expression"),
            ("0 2 * * NOPE", "invalid cron expression"),
        ] {
            let error = CronSchedule::parse(expression, "UTC").unwrap_err();
            assert!(error.contains(part), "{expression}: {error}");
        }
    }

    #[test]
    fn refuses_an_unknown_time_zone() {
        assert_eq!(
            CronSchedule::parse("0 2 * * *", "Mars/Olympus").unwrap_err(),
            "unknown time zone 'Mars/Olympus'"
        );
    }

    #[test]
    fn refuses_a_schedule_that_runs_too_often() {
        for expression in ["* * * * *", "*/2 * * * *", "0,3 4 * * *", "*/1 2 1 1 *"] {
            assert_eq!(
                CronSchedule::parse(expression, "UTC").unwrap_err(),
                "a schedule runs at most once every 5 minutes",
                "{expression}"
            );
        }
        for expression in ["*/5 * * * *", "0 */6 * * *", "15 3 1 * *", "0 0 29 2 *"] {
            assert!(
                CronSchedule::parse(expression, "UTC").is_ok(),
                "{expression}"
            );
        }
    }

    #[test]
    fn refuses_a_date_that_never_comes() {
        assert_eq!(
            CronSchedule::parse("0 0 31 2 *", "UTC").unwrap_err(),
            "the cron expression never matches a date"
        );
    }
}
