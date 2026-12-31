//! FerrisGit's analysis engine: analysers read a checkout and produce findings, written as SARIF.
//!
//! It runs in a pipeline's job, so the analysis scales with the runners and the server stays light. It knows nothing of the
//! server: SARIF is all they share, and the server reads the findings of other tools the same way.

pub mod analysers;
pub mod checkout;
pub mod engine;
pub mod finding;
pub mod sarif;
