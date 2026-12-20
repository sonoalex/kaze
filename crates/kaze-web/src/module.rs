//! Self-contained modules that are mounted on an [`App`] under a prefix.

use crate::app::App;

/// Defines a self-contained bounded context / module.
pub trait Module {
    /// Base prefix for the module's routes (e.g. "/api/v1/users").
    fn prefix(&self) -> &str {
        ""
    }

    /// Registers dependencies (ports -> adapters), middleware and routes.
    fn configure(&self, app: &mut App);
}
