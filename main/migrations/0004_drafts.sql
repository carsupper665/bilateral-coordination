-- 摘要草稿（原稿寫入後不再更新）與審核紀錄（只增不改）。陣列欄位存 JSON 字串。
CREATE TABLE drafts (
    draft_id TEXT NOT NULL PRIMARY KEY,
    user_id TEXT NOT NULL,
    staff_id TEXT NOT NULL,
    question TEXT NOT NULL,
    used_sessions TEXT NOT NULL,
    text TEXT NOT NULL,
    facts TEXT NOT NULL,
    limits TEXT NOT NULL,
    unverified_numbers TEXT NOT NULL,
    model TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE INDEX drafts_user ON drafts (user_id, created_at_ms);

CREATE TABLE draft_reviews (
    review_id INTEGER PRIMARY KEY AUTOINCREMENT,
    draft_id TEXT NOT NULL REFERENCES drafts (draft_id),
    staff_id TEXT NOT NULL,
    edited_text TEXT,
    approved INTEGER NOT NULL,
    at_ms INTEGER NOT NULL
);
