use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::RwLock;

use crate::domain::Domain;
use super::{Session, SessionId, SessionStore};

/// In-memory session store using a RwLock-protected HashMap.
pub struct InMemorySessionStore<D: Domain> {
    sessions: RwLock<HashMap<SessionId, Session<D>>>,
}

impl<D: Domain> InMemorySessionStore<D> {
    pub fn new() -> Self {
        Self {
            sessions: RwLock::new(HashMap::new()),
        }
    }
}

impl<D: Domain> Default for InMemorySessionStore<D> {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl<D: Domain> SessionStore<D> for InMemorySessionStore<D>
where
    Session<D>: Clone + Send + Sync,
{
    async fn create(&self, session: Session<D>) -> Result<SessionId> {
        let id = session.id.clone();
        let mut sessions = self.sessions.write().await;
        if sessions.contains_key(&id) {
            return Err(anyhow!("Session with ID {} already exists", id));
        }
        sessions.insert(id.clone(), session);
        Ok(id)
    }

    async fn get(&self, id: &SessionId) -> Result<Option<Session<D>>> {
        let sessions = self.sessions.read().await;
        Ok(sessions.get(id).cloned())
    }

    async fn update(&self, id: &SessionId, session: Session<D>) -> Result<()> {
        let mut sessions = self.sessions.write().await;
        if !sessions.contains_key(id) {
            return Err(anyhow!("Session with ID {} not found", id));
        }
        sessions.insert(id.clone(), session);
        Ok(())
    }

    async fn delete(&self, id: &SessionId) -> Result<()> {
        let mut sessions = self.sessions.write().await;
        sessions.remove(id);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<SessionId>> {
        let sessions = self.sessions.read().await;
        Ok(sessions.keys().cloned().collect())
    }
}
