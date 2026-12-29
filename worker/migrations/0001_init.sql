-- Every row belongs to a space, and the space is part of every key. A task can
-- only name a project of its own space: the foreign key says so, whatever the
-- code above it does.
CREATE TABLE project(
    space TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    target_on TEXT,
    repo_remote TEXT,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    updated_by TEXT NOT NULL,
    -- Deleted projects are kept, and their tasks still name them, so that
    -- restoring one brings it back as it was.
    deleted_at TEXT,
    PRIMARY KEY(space, id)
);
CREATE UNIQUE INDEX project_name ON project(space, name COLLATE NOCASE) WHERE deleted_at IS NULL;
CREATE TABLE task(
    space TEXT NOT NULL,
    id TEXT NOT NULL,
    title TEXT NOT NULL CHECK(length(trim(title))>0),
    next_action TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL CHECK(state IN ('inbox','next','waiting','later','done')),
    today INTEGER NOT NULL DEFAULT 0 CHECK(today IN (0,1)),
    waiting_for TEXT,
    review_on TEXT,
    links_json TEXT NOT NULL DEFAULT '[]',
    tags_json TEXT NOT NULL DEFAULT '[]',
    project_id TEXT,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>0),
    created_at TEXT NOT NULL,
    created_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    updated_by TEXT NOT NULL,
    PRIMARY KEY(space, id),
    FOREIGN KEY(space, project_id) REFERENCES project(space, id),
    CHECK(today=0 OR state='next')
);
