//! Polymorphic likes persisted in SQLite. All I/O runs on Tokio's blocking pool.

use rusqlite::{Connection, TransactionBehavior, params};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{sync::Mutex, task::spawn_blocking};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("user, target type and target ID must not be blank")]
    InvalidIdentity,
    #[error("database path must not be empty")]
    InvalidPath,
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Worker(#[from] tokio::task::JoinError),
}

type Result<T> = std::result::Result<T, Error>;

/// An ID is unique within its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: String,
    pub id: String,
}

impl Target {
    pub fn new(kind: impl Into<String>, id: impl ToString) -> Self {
        Self {
            kind: kind.into(),
            id: id.to_string(),
        }
    }

    pub fn user(id: impl ToString) -> Self {
        Self::new("user", id)
    }
}

#[derive(Clone)]
pub struct LikeStore(Arc<Mutex<Connection>>);

impl LikeStore {
    /// Opens or creates a SQLite file and initializes its dedicated table.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        if path.as_os_str().is_empty() {
            return Err(Error::InvalidPath);
        }
        spawn_blocking(move || {
            let db = Connection::open(path)?;
            db.busy_timeout(Duration::from_secs(5))?;
            db.execute_batch(include_str!("schema.sql"))?;
            Ok(Self(Arc::new(Mutex::new(db))))
        })
        .await?
    }

    async fn run<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let mut db = self.0.clone().lock_owned().await;
        Ok(spawn_blocking(move || op(&mut db)).await??)
    }

    /// Creates a like or returns the original row, including its ID and creation time.
    pub async fn like(&self, user: &str, target: &Target) -> Result<Like> {
        validate(user, target)?;
        let (user, target) = (user.to_owned(), target.clone());
        self.run(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let key = params![user, target.kind, target.id];
            tx.execute(INSERT_LIKE, key)?;
            let record = tx.query_row(
                "SELECT * FROM overtrue_likes
                 WHERE user_id=? AND likeable_type=? AND likeable_id=?",
                key,
                Like::from_row,
            )?;
            tx.commit()?;
            Ok(record)
        })
        .await
    }

    /// Idempotent: removing a missing like also succeeds.
    pub async fn unlike(&self, user: &str, target: &Target) -> Result<()> {
        validate(user, target)?;
        let (user, target) = (user.to_owned(), target.clone());
        self.run(move |db| {
            db.execute(DELETE_LIKE, params![user, target.kind, target.id])?;
            Ok(())
        })
        .await
    }

    /// Atomically toggles a like and returns the resulting liked state.
    pub async fn toggle(&self, user: &str, target: &Target) -> Result<bool> {
        validate(user, target)?;
        let (user, target) = (user.to_owned(), target.clone());
        self.run(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let key = params![user, target.kind, target.id];
            let liked = tx.execute(DELETE_LIKE, key)? == 0;
            if liked {
                tx.execute(INSERT_LIKE, key)?;
            }
            tx.commit()?;
            Ok(liked)
        })
        .await
    }

    pub async fn has_liked(&self, user: &str, target: &Target) -> Result<bool> {
        let (user, target) = (user.to_owned(), target.clone());
        self.run(move |db| {
            db.query_row(
                "SELECT EXISTS (SELECT 1 FROM overtrue_likes
                 WHERE user_id=? AND likeable_type=? AND likeable_id=?)",
                params![user, target.kind, target.id],
                |row| row.get(0),
            )
        })
        .await
    }

    /// Single-query lookup for a page of mixed targets, preserving order and duplicates.
    pub async fn attach_like_status(
        &self,
        user: &str,
        targets: &[Target],
    ) -> Result<Vec<LikeStatus>> {
        if targets.is_empty() {
            return Ok(vec![]);
        }
        let keys: Vec<_> = targets
            .iter()
            .map(|target| (&target.kind, &target.id))
            .collect();
        let batch = serde_json::to_string(&keys)?;
        let user = user.to_owned();
        let states: Vec<bool> = self
            .run(move |db| {
                // Bind one JSON array so the page size does not consume SQLite's parameter budget.
                let mut query = db.prepare(
                    "SELECT l.id IS NOT NULL FROM json_each(?1) AS t
                 LEFT JOIN overtrue_likes AS l
                 ON l.user_id=?2 AND l.likeable_type=json_extract(t.value,'$[0]')
                     AND l.likeable_id=json_extract(t.value,'$[1]')
                 ORDER BY t.key",
                )?;
                query
                    .query_map(params![batch, user], |row| row.get(0))?
                    .collect()
            })
            .await?;
        Ok(targets
            .iter()
            .cloned()
            .zip(states)
            .map(|(target, has_liked)| LikeStatus { target, has_liked })
            .collect())
    }

    pub async fn total_likers(&self, target: &Target) -> Result<i64> {
        let target = target.clone();
        self.run(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM overtrue_likes WHERE likeable_type=? AND likeable_id=?",
                params![target.kind, target.id],
                |row| row.get(0),
            )
        })
        .await
    }

    pub async fn total_likes(&self, user: &str) -> Result<i64> {
        let user = user.to_owned();
        self.run(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM overtrue_likes WHERE user_id=?",
                [user],
                |row| row.get(0),
            )
        })
        .await
    }

    /// Lists the users who liked this target, newest first.
    pub async fn likers(&self, target: &Target, limit: u32, offset: u32) -> Result<Vec<String>> {
        let target = target.clone();
        self.run(move |db| {
            let mut query = db.prepare(
                "SELECT user_id FROM overtrue_likes WHERE likeable_type=? AND likeable_id=?
                 ORDER BY id DESC LIMIT ? OFFSET ?",
            )?;
            query
                .query_map(params![target.kind, target.id, limit, offset], |row| {
                    row.get(0)
                })?
                .collect()
        })
        .await
    }

    /// Lists a user's likes, optionally filtered by target type, newest first.
    pub async fn likes(
        &self,
        user: &str,
        kind: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Like>> {
        let (user, kind) = (user.to_owned(), kind.map(str::to_owned));
        self.run(move |db| {
            let mut query = db.prepare(
                "SELECT * FROM overtrue_likes WHERE user_id=?1 AND (?2 IS NULL OR likeable_type=?2)
                 ORDER BY id DESC LIMIT ?3 OFFSET ?4",
            )?;
            query
                .query_map(params![user, kind, limit, offset], Like::from_row)?
                .collect()
        })
        .await
    }
}

const INSERT_LIKE: &str = "INSERT INTO overtrue_likes (user_id, likeable_type, likeable_id)
    VALUES (?, ?, ?) ON CONFLICT(user_id, likeable_type, likeable_id) DO NOTHING";
const DELETE_LIKE: &str = "DELETE FROM overtrue_likes
    WHERE user_id=? AND likeable_type=? AND likeable_id=?";

fn validate(user: &str, target: &Target) -> Result<()> {
    if user.trim().is_empty() || target.id.trim().is_empty() || target.kind.trim().is_empty() {
        return Err(Error::InvalidIdentity);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LikeStatus {
    pub target: Target,
    pub has_liked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Like {
    pub id: i64,
    pub user: String,
    pub target: Target,
    /// Unix seconds.
    pub created_at: i64,
}

impl Like {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            user: row.get("user_id")?,
            target: Target {
                kind: row.get("likeable_type")?,
                id: row.get("likeable_id")?,
            },
            created_at: row.get("created_at")?,
        })
    }
}
