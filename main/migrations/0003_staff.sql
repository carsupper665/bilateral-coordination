CREATE TABLE staff (
    staff_id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL
);

CREATE TABLE grants (
    staff_id TEXT NOT NULL REFERENCES staff (staff_id),
    user_id TEXT NOT NULL,
    PRIMARY KEY (staff_id, user_id)
);

INSERT INTO staff (staff_id, name) VALUES
    ('T01', '林治療師'),
    ('T02', '陳老師');

INSERT INTO grants (staff_id, user_id) VALUES
    ('T01', 'K01'),
    ('T01', 'K02'),
    ('T02', 'K02'),
    ('T02', 'K03');
