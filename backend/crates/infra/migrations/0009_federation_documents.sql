-- Documents exchanged with linked partners (E05-08): invoices (`ff:Invoice`) sent to and received from partner
-- instances, their attachments and the status reports (`ff:InvoiceStatus`). The files themselves are in the S3 bucket
-- `data` under `documents/` (docs/storage.md S1); only metadata and checksums are kept here.
-- No row refers to `federation_links`: the documents are business records and stay when a link ends (GoBD).
CREATE TABLE federation_documents (
    id               uuid        PRIMARY KEY,
    -- `outgoing`: this instance issued the invoice; `incoming`: a partner sent it.
    direction        text        NOT NULL CHECK (direction IN ('outgoing', 'incoming')),
    partner_domain   text        NOT NULL,
    partner_actor    text        NOT NULL,
    -- `id` of the `ff:Invoice` object; unique per direction, so a delivery that arrives twice is stored once.
    object_id        text        NOT NULL,
    invoice_number   text        NOT NULL,
    issue_date       text        NOT NULL,
    currency         text        NOT NULL,
    gross_total      text        NOT NULL,
    -- The `ff:Invoice` object as sent or received.
    invoice          jsonb       NOT NULL,
    -- outgoing: `pending` (stored, not yet delivered), `delivered`, `failed`;
    -- incoming: `draft` (the recipient decides), `rejected` (refused on arrival, e.g. wrong checksum).
    state            text        NOT NULL CHECK (state IN ('pending', 'delivered', 'failed', 'draft', 'rejected')),
    delivery_error   text,
    -- Latest status of the recipient (`ff:InvoiceStatus` `status`), when it was published.
    status           text,
    status_reason    text,
    status_published timestamptz,
    created_at       timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at       timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (direction, object_id)
);

CREATE INDEX federation_documents_created_idx ON federation_documents (created_at DESC, id);

-- Attachments of a document (`ff:Invoice` `attachment`). A refused invoice has none.
CREATE TABLE federation_document_files (
    document_id uuid    NOT NULL REFERENCES federation_documents (id),
    position    integer NOT NULL CHECK (position >= 0),
    role        text    NOT NULL CHECK (role IN ('pdf', 'xml', 'other')),
    media_type  text    NOT NULL,
    name        text,
    -- Lower-case hex SHA-256 of the content.
    sha256      text    NOT NULL,
    size        bigint  NOT NULL CHECK (size >= 0),
    -- Object key in the bucket `data`.
    storage_key text    NOT NULL,
    PRIMARY KEY (document_id, position)
);

-- Status reports of a document, sent (`sent`: by this instance as recipient) and received (`received`: from the
-- recipient of an outgoing invoice). `status_id` is the `id` of the `ff:InvoiceStatus` object, so a report that
-- arrives twice is stored once.
CREATE TABLE federation_document_statuses (
    status_id         text        PRIMARY KEY,
    document_id       uuid        NOT NULL REFERENCES federation_documents (id),
    direction         text        NOT NULL CHECK (direction IN ('sent', 'received')),
    status            text        NOT NULL,
    reason            text,
    payment_date      text,
    paid_amount       text,
    payment_reference text,
    published         timestamptz NOT NULL,
    -- Whether a `sent` report reached the partner.
    delivered         boolean     NOT NULL,
    recorded_at       timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX federation_document_statuses_document_idx ON federation_document_statuses (document_id, published);
