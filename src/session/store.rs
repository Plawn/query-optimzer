//! Session storage trait for persistence abstraction.

use anyhow::Result;
use async_trait::async_trait;

use super::{Session, SessionId};

/// Trait for session persistence.
///
/// Implement this trait to provide custom storage backends (e.g., PostgreSQL, Redis, file-based).
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Create a new session in the store.
    async fn create(&self, session: Session) -> Result<SessionId>;

    /// Get a session by ID.
    async fn get(&self, id: &SessionId) -> Result<Option<Session>>;

    /// Update an existing session.
    async fn update(&self, id: &SessionId, session: Session) -> Result<()>;

    /// Delete a session.
    async fn delete(&self, id: &SessionId) -> Result<()>;

    /// List all session IDs.
    async fn list(&self) -> Result<Vec<SessionId>>;
}
