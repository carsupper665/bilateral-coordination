CREATE TABLE users (
    user_id TEXT NOT NULL PRIMARY KEY,
    goal_badge TEXT,
    created_at_ms BIGINT NOT NULL
);

CREATE TABLE sessions (
    session_id TEXT NOT NULL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (user_id),
    started_at_ms BIGINT NOT NULL,
    source TEXT NOT NULL,
    calibration_version BIGINT,
    difficulty TEXT NOT NULL,
    format TEXT NOT NULL,
    trials INTEGER,
    duration_ms INTEGER,
    answer_ms INTEGER NOT NULL,
    status TEXT NOT NULL,
    abort_reason TEXT,
    questions INTEGER NOT NULL,
    hits INTEGER NOT NULL,
    first_try INTEGER NOT NULL,
    misses INTEGER NOT NULL,
    left_hits INTEGER NOT NULL,
    right_hits INTEGER NOT NULL,
    best_streak INTEGER NOT NULL,
    rt_left_ms DOUBLE PRECISION,
    rt_left_n INTEGER NOT NULL,
    rt_right_ms DOUBLE PRECISION,
    rt_right_n INTEGER NOT NULL,
    badges TEXT NOT NULL
);

CREATE INDEX sessions_by_user ON sessions (user_id, started_at_ms);

CREATE TABLE trials (
    session_id TEXT NOT NULL REFERENCES sessions (session_id),
    trial_index INTEGER NOT NULL,
    target TEXT NOT NULL,
    left_dist INTEGER NOT NULL,
    right_dist INTEGER NOT NULL,
    hit INTEGER NOT NULL,
    first_try INTEGER NOT NULL,
    wrong_shots INTEGER NOT NULL,
    first_side TEXT,
    prompt_at_ms BIGINT NOT NULL,
    first_at_ms BIGINT,
    reaction_ms BIGINT,
    PRIMARY KEY (session_id, trial_index)
);
