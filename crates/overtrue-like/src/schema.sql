CREATE TABLE IF NOT EXISTS overtrue_likes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id TEXT NOT NULL,
    likeable_type TEXT NOT NULL,
    likeable_id TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (user_id, likeable_type, likeable_id)
);
CREATE INDEX IF NOT EXISTS overtrue_likers
    ON overtrue_likes (likeable_type, likeable_id, id DESC);
CREATE INDEX IF NOT EXISTS overtrue_user_likes
    ON overtrue_likes (user_id, id DESC);
