//! Test-only doubles shared across `use_cases`' unit tests, by area.

use std::sync::Mutex;

mod accounts;
mod authentication;
mod events;
mod instance;
mod issue_types;
mod issues;
mod merge_requests;
mod pipelines;
mod releases;
mod repositories;
mod runners;
mod wikis;

pub use accounts::*;
pub use authentication::*;
pub use events::*;
pub use instance::*;
pub use issue_types::*;
pub use issues::*;
pub use merge_requests::*;
pub use pipelines::*;
pub use releases::*;
pub use repositories::*;
pub use runners::*;
pub use wikis::*;

/// First matching row, cloned out of the lock.
fn find_in<T: Clone>(rows: &Mutex<Vec<T>>, matches: impl Fn(&T) -> bool) -> Option<T> {
    rows.lock()
        .unwrap()
        .iter()
        .find(|row| matches(row))
        .cloned()
}

/// All matching rows, in insertion order.
fn filter_in<T: Clone>(rows: &Mutex<Vec<T>>, keep: impl Fn(&T) -> bool) -> Vec<T> {
    rows.lock()
        .unwrap()
        .iter()
        .filter(|row| keep(row))
        .cloned()
        .collect()
}

/// Updates the first matching row and does nothing if none matches, like an `UPDATE` hitting zero rows.
fn update_in<T>(rows: &Mutex<Vec<T>>, matches: impl Fn(&T) -> bool, change: impl FnOnce(&mut T)) {
    if let Some(row) = rows.lock().unwrap().iter_mut().find(|row| matches(row)) {
        change(row);
    }
}

/// A SQL `LIMIT` as a count: negative selects nothing.
fn row_limit(limit: i64) -> usize {
    limit.max(0) as usize
}
