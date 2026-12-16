-- Blocklist of the federation (E05-10): domains the instance does not talk to. A block covers the domain and all its
-- subdomains. `domain` is the lower-case domain as in `federation_links`, optionally with a port.
CREATE TABLE federation_blocks (
    domain     text PRIMARY KEY CHECK (domain = lower(domain) AND length(domain) BETWEEN 1 AND 253),
    reason     text NOT NULL DEFAULT '' CHECK (length(reason) <= 500),
    created_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
