//! The analysers FerrisGit ships.

mod conflict_markers;

use crate::engine::Analyser;

pub fn all() -> Vec<Box<dyn Analyser>> {
    vec![Box::new(conflict_markers::ConflictMarkers)]
}
