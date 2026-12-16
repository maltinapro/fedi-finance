-- Links to business partners over the federation (E05-06): one row per partner instance, with the state of the
-- handshake (see `fedifinance_federation::handshake`). Only the state and the ids of the `Follow` activities are kept;
-- the activities themselves are in `federation_inbox`, the history is in the audit log.
CREATE TABLE federation_links (
    -- Domain of the partner instance, e.g. `f1.com`; one link per domain.
    domain         text        PRIMARY KEY,
    actor_url      text        NOT NULL,
    state          text        NOT NULL CHECK (state IN ('requested', 'received', 'linked', 'rejected', 'removed')),
    -- `id` of the `Follow` this instance sent, and of the one the partner sent.
    local_follow   text,
    remote_follow  text,
    -- Counts the changes; a change only succeeds if it saw the latest one (optimistic locking).
    revision       bigint      NOT NULL DEFAULT 1,
    created_at     timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at     timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX federation_links_state ON federation_links (state, updated_at DESC);
