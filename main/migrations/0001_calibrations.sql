CREATE TABLE calibrations (
    version INTEGER NOT NULL PRIMARY KEY,
    created_at_ms BIGINT NOT NULL,
    step TEXT NOT NULL,
    offset_fl REAL, offset_fr REAL, offset_rl REAL, offset_rr REAL,
    scale_fl REAL, scale_fr REAL, scale_rl REAL, scale_rr REAL,
    weight_kg_fl REAL, weight_kg_fr REAL, weight_kg_rl REAL, weight_kg_rr REAL
);
