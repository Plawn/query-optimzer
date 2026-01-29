//! In-memory session store implementation.

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::RwLock;

use super::{Session, SessionId, SessionStore};

/// In-memory session store using a RwLock-protected HashMap.
///
/// This is suitable for development and single-process deployments.
/// For production use with multiple processes, implement a database-backed store.
pub struct InMemorySessionStore {
    sessions: RwLock<HashMap<SessionId, Session>>,
}

impl InMemorySessionStore {
    /// Create a new empty in-memory session store.
    pub fn new() -> Self {
        Self {
            sessions: RwLock::new(HashMap::new()),
        }
    }
}

impl Default for InMemorySessionStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SessionStore for InMemorySessionStore {
    async fn create(&self, session: Session) -> Result<SessionId> {
        let id = session.id.clone();
        let mut sessions = self.sessions.write().await;
        if sessions.contains_key(&id) {
            return Err(anyhow!("Session with ID {} already exists", id));
        }
        sessions.insert(id.clone(), session);
        Ok(id)
    }

    async fn get(&self, id: &SessionId) -> Result<Option<Session>> {
        let sessions = self.sessions.read().await;
        Ok(sessions.get(id).cloned())
    }

    async fn update(&self, id: &SessionId, session: Session) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::session::{SessionStatus, OptimizationState};
    use chrono::Utc;

    fn make_test_session(id: &str) -> Session {
        Session {
            id: id.to_string(),
            status: SessionStatus::Pending,
            config: AppConfig::default(),
            state: OptimizationState::default(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn test_create_and_get() {
        let store = InMemorySessionStore::new();
        let session = make_test_session("test-1");

        let id = store.create(session.clone()).await.unwrap();
        assert_eq!(id, "test-1");

        let retrieved = store.get(&id).await.unwrap().unwrap();
        assert_eq!(retrieved.id, "test-1");
    }

    #[tokio::test]
    async fn test_update() {
        let store = InMemorySessionStore::new();
        let session = make_test_session("test-2");
        store.create(session).await.unwrap();

        let mut updated = make_test_session("test-2");
        updated.status = SessionStatus::Running;
        store.update(&"test-2".to_string(), updated).await.unwrap();

        let retrieved = store.get(&"test-2".to_string()).await.unwrap().unwrap();
        assert!(matches!(retrieved.status, SessionStatus::Running));
    }

    #[tokio::test]
    async fn test_delete() {
        let store = InMemorySessionStore::new();
        let session = make_test_session("test-3");
        store.create(session).await.unwrap();

        store.delete(&"test-3".to_string()).await.unwrap();

        let retrieved = store.get(&"test-3".to_string()).await.unwrap();
        assert!(retrieved.is_none());
    }

    #[tokio::test]
    async fn test_list() {
        let store = InMemorySessionStore::new();
        store.create(make_test_session("a")).await.unwrap();
        store.create(make_test_session("b")).await.unwrap();

        let ids = store.list().await.unwrap();
        assert_eq!(ids.len(), 2);
    }
}
