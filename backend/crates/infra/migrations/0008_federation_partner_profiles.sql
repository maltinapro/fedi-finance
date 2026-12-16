-- Company data received from linked partners (E05-07): the latest released view of every partner instance, as it
-- arrived in an `Update` or was fetched. The partner is the only writer of its data; a row is replaced by a higher
-- `version` (or by an explicit fetch) and removed when the link ends.
CREATE TABLE federation_partner_profiles (
    -- Domain of the partner instance; refers to its link.
    domain      text        PRIMARY KEY REFERENCES federation_links (domain) ON DELETE CASCADE,
    actor_url   text        NOT NULL,
    -- Version number of the partner's master data (`ff:Company` `version`).
    version     bigint      NOT NULL CHECK (version >= 1),
    -- The `ff:Company` object without context, keys and endpoints: only the released master data.
    data        jsonb       NOT NULL,
    -- When the stored version arrived.
    received_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
