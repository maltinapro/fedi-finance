-- Fallback for partners without FediFinance (E05-11): an invoice is made available to the recipient as a download link
-- that is sent by e-mail. The files are in the S3 bucket `data` under `documents/fallback/` (docs/storage.md S1); only
-- metadata, checksums and the hash of the link's token are kept here. The e-mail itself carries no attachment.
CREATE TABLE fallback_deliveries (
    id                  uuid        PRIMARY KEY,
    -- Only what is needed to prove to whom the invoice was sent (GoBD) and to send the link again.
    recipient_email     text        NOT NULL,
    recipient_name      text,
    invoice_number      text        NOT NULL,
    issue_date          text        NOT NULL,
    currency            text        NOT NULL,
    gross_total         text        NOT NULL,
    language            text        NOT NULL CHECK (language IN ('de', 'en')),
    -- Whether the e-mail carried the hint "receive invoices directly with FediFinance" (setting of the tenant at the
    -- time of sending).
    invite_hint         boolean     NOT NULL,
    -- Lower-case hex SHA-256 of the token in the download link; the token itself is never stored.
    token_hash          text        NOT NULL UNIQUE,
    expires_at          timestamptz NOT NULL,
    -- `pending` (stored, e-mail not yet sent), `sent`, `failed` (the mail server did not take the e-mail).
    state               text        NOT NULL CHECK (state IN ('pending', 'sent', 'failed')),
    send_error          text,
    sent_at             timestamptz,
    first_downloaded_at timestamptz,
    created_by          text        NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at          timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX fallback_deliveries_created_idx ON fallback_deliveries (created_at DESC, id);

CREATE TABLE fallback_delivery_files (
    delivery_id uuid    NOT NULL REFERENCES fallback_deliveries (id),
    position    integer NOT NULL CHECK (position >= 0),
    role        text    NOT NULL CHECK (role IN ('pdf', 'xml', 'other')),
    media_type  text    NOT NULL,
    name        text,
    -- Lower-case hex SHA-256 of the content.
    sha256      text    NOT NULL,
    size        bigint  NOT NULL CHECK (size >= 0),
    -- Object key in the bucket `data`.
    storage_key text    NOT NULL,
    PRIMARY KEY (delivery_id, position)
);

-- Settings of the tenant for the fallback; one row (`id` is always true).
CREATE TABLE fallback_settings (
    id          boolean     PRIMARY KEY DEFAULT true CHECK (id),
    -- Whether the e-mail to a recipient without FediFinance points out that invoices can be received directly.
    invite_hint boolean     NOT NULL DEFAULT true,
    updated_at  timestamptz NOT NULL DEFAULT clock_timestamp()
);
INSERT INTO fallback_settings (id) VALUES (true);
