-- VAT identification number checks (E04-07): every check is logged, so the result stays traceable.
-- Only the number and the verdict are stored, never the name or address a VIES lookup may return (data minimisation).
CREATE TABLE vat_checks (
    id             uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    vat_id         text        NOT NULL,
    partner_id     uuid,
    checked_at     timestamptz NOT NULL DEFAULT now(),
    checked_by     text        NOT NULL,
    format_valid   boolean     NOT NULL,
    -- NULL for countries without a check-digit rule implemented here.
    checksum_valid boolean,
    -- NULL if VIES was not asked (not configured).
    vies_status    text        CHECK (vies_status IN ('valid', 'invalid', 'unavailable')),
    -- valid: confirmed by VIES; invalid: refuted; unconfirmed: plausible but not confirmed.
    outcome        text        NOT NULL CHECK (outcome IN ('valid', 'invalid', 'unconfirmed'))
);

CREATE INDEX vat_checks_vat_id ON vat_checks (vat_id, checked_at DESC);
CREATE INDEX vat_checks_partner ON vat_checks (partner_id, checked_at DESC) WHERE partner_id IS NOT NULL;

-- Notifications (E04-14): created by other modules through the domain interface, never over HTTP.
CREATE TABLE notifications (
    id             uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    kind           text        NOT NULL,
    title          text        NOT NULL,
    -- Reference the UI jumps to (e.g. entity_type `partner` and its id).
    entity_type    text,
    entity_id      text,
    -- NULL: every signed-in user; otherwise only users holding this role.
    recipient_role text,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX notifications_created ON notifications (created_at DESC);

-- Read state is kept per user.
CREATE TABLE notification_reads (
    notification_id uuid        NOT NULL REFERENCES notifications (id) ON DELETE CASCADE,
    subject         text        NOT NULL,
    read_at         timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (notification_id, subject)
);
