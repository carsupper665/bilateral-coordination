CREATE TABLE draft_rejections (
    draft_id TEXT PRIMARY KEY NOT NULL REFERENCES drafts (draft_id)
);
