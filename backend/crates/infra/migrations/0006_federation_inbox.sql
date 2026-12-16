-- Inbox of the federation (E05-05): signed activities of other instances, and the nonces of their signatures.

-- Nonces of accepted signatures. A nonce is accepted once per key until the signature has expired (replay
-- protection); afterwards the time window of the signature rejects it, so the row can go.
CREATE TABLE federation_nonces (
    key_id      text        NOT NULL,
    nonce       text        NOT NULL,
    expires_at  timestamptz NOT NULL,
    PRIMARY KEY (key_id, nonce)
);

CREATE INDEX federation_nonces_expires_at ON federation_nonces (expires_at);

-- Received activities. The raw body is kept as received (it is what the signature covers); processing (E05-06 and
-- later) reads from here. One activity is stored once, however often the sender delivers it.
CREATE TABLE federation_inbox (
    id           bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- `id` of the activity, an absolute URL on the origin of the sender.
    activity_id  text        NOT NULL UNIQUE,
    -- Actor URL of the sender; verified to be the owner of `key_id`.
    actor        text        NOT NULL,
    -- Key whose signature authenticated the delivery.
    key_id       text        NOT NULL,
    body         bytea       NOT NULL,
    received_at  timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX federation_inbox_actor ON federation_inbox (actor, id);
