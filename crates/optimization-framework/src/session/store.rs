use anyhow::Result;
use async_trait::async_trait;

use crate::domain::Domain;
use super::{Session, SessionId};

/// Trait for session persistence, parameterized by the Domain.
#[async_trait]
pub trait SessionStore<D: Domain>: Send + Sync {
    async fn create(&self, session: Session<D>) -> Result<SessionId>;
    async fn get(&self, id: &SessionId) -> Result<Option<Session<D>>>;
    async fn update(&self, id: &SessionId, session: Session<D>) -> Result<()>;
    async fn delete(&self, id: &SessionId) -> Result<()>;
    async fn list(&self) -> Result<Vec<SessionId>>;
}
