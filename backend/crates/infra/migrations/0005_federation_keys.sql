-- Signing keys of the instance for the federation (E05-04). The private key is stored only encrypted (sealed by the
-- application with a key that is not in the database) and only as long as the key signs.
CREATE TABLE federation_keys (
    -- Serial number; it is part of the key id in the actor document (`<actor>#key-<id>`).
    id                  bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    algorithm           text        NOT NULL DEFAULT 'ed25519' CHECK (algorithm = 'ed25519'),
    public_key          bytea       NOT NULL CHECK (octet_length(public_key) = 32),
    sealed_private_key  bytea,
    created_at          timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Set when the key was rotated out: it no longer signs and its private key is gone.
    retired_at          timestamptz,
    -- Until when a retired key stays in the actor document, so that signatures made before the rotation stay
    -- verifiable (also for partners that cache the actor).
    publish_until       timestamptz,
    CHECK ((retired_at IS NULL) = (publish_until IS NULL)),
    CHECK ((retired_at IS NULL) = (sealed_private_key IS NOT NULL))
);

-- At most one key signs at any time.
CREATE UNIQUE INDEX federation_keys_one_active ON federation_keys ((true)) WHERE retired_at IS NULL;
