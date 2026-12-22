-- Posting engine (E06-02): journal entries with their lines, and the rules of the classification.

-- Rules of the rule engine. Only `active` rules classify. Learned rules start as `proposed` and need a person's
-- decision. The content of a rule never changes (postings refer to it), only its status.
CREATE TABLE posting_rules (
    id             uuid        PRIMARY KEY,
    -- Normalised words separated by spaces (fedifinance_domain::classification).
    pattern        text        NOT NULL CHECK (char_length(pattern) BETWEEN 2 AND 200),
    -- Deleting is only possible in the reset of the chart of accounts, while nothing is posted.
    debit_account  text        NOT NULL REFERENCES accounts (number) ON DELETE CASCADE,
    credit_account text        NOT NULL REFERENCES accounts (number) ON DELETE CASCADE,
    origin         text        NOT NULL CHECK (origin IN ('manual', 'learned')),
    status         text        NOT NULL CHECK (status IN ('proposed', 'active', 'rejected', 'retired')),
    -- Evidence of a learned rule: bookings with the pattern and these accounts, and all bookings with the pattern.
    support        integer     NOT NULL DEFAULT 0 CHECK (support >= 0),
    total          integer     NOT NULL DEFAULT 0 CHECK (total >= support),
    created_by     text        NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT clock_timestamp(),
    decided_by     text,
    decided_at     timestamptz,
    CHECK (debit_account <> credit_account),
    CHECK ((status = 'proposed') = (decided_at IS NULL)),
    CHECK ((decided_at IS NULL) = (decided_by IS NULL))
);

CREATE UNIQUE INDEX posting_rules_one_active ON posting_rules (pattern) WHERE status = 'active';
CREATE UNIQUE INDEX posting_rules_one_open ON posting_rules (pattern, debit_account, credit_account)
    WHERE status IN ('proposed', 'active');

CREATE FUNCTION posting_rules_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF ROW(NEW.id, NEW.pattern, NEW.debit_account, NEW.credit_account, NEW.origin, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM
       ROW(OLD.id, OLD.pattern, OLD.debit_account, OLD.credit_account, OLD.origin, OLD.created_by, OLD.created_at)
    THEN
        RAISE EXCEPTION 'the content of a posting rule cannot be changed' USING ERRCODE = 'restrict_violation';
    END IF;
    IF (OLD.status = 'proposed' AND NEW.status IN ('proposed', 'active', 'rejected'))
       OR (OLD.status = 'active' AND NEW.status = 'retired')
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'a % posting rule cannot become %', OLD.status, NEW.status USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER posting_rules_immutable
    BEFORE UPDATE ON posting_rules
    FOR EACH ROW EXECUTE FUNCTION posting_rules_guard();

-- The journal. Entries and lines are append-only (GoBD): corrections are reversal entries (E06-03).
CREATE TABLE journal_entries (
    id            uuid        PRIMARY KEY,
    fiscal_year   integer     NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 2999),
    period        integer     NOT NULL CHECK (period BETWEEN 1 AND 12),
    -- Gapless per fiscal year, assigned under an advisory lock.
    number        bigint      NOT NULL CHECK (number > 0),
    booking_date  date        NOT NULL,
    reference     text        NOT NULL CHECK (char_length(reference) BETWEEN 1 AND 64),
    text          text        NOT NULL CHECK (char_length(text) BETWEEN 1 AND 200),
    counterparty  text        CHECK (char_length(counterparty) BETWEEN 1 AND 200),
    line_count    integer     NOT NULL CHECK (line_count BETWEEN 2 AND 100),
    -- Account with the largest amount on each side; the classification learns from these.
    main_debit    text        NOT NULL,
    main_credit   text        NOT NULL,
    -- Normalised words of counterparty and text, to find similar bookings.
    words         text[]      NOT NULL,
    -- The rule that applied when the entry was posted, and whether the person followed it.
    rule_id       uuid        REFERENCES posting_rules (id),
    rule_followed boolean,
    created_by    text        NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (fiscal_year, number),
    CHECK ((rule_id IS NULL) = (rule_followed IS NULL))
);

CREATE INDEX journal_entries_words ON journal_entries USING gin (words);
CREATE INDEX journal_entries_rule ON journal_entries (rule_id) WHERE rule_id IS NOT NULL;

CREATE TABLE journal_lines (
    entry_id     uuid    NOT NULL REFERENCES journal_entries (id),
    position     integer NOT NULL CHECK (position BETWEEN 1 AND 100),
    account      text    NOT NULL REFERENCES accounts (number),
    side         text    NOT NULL CHECK (side IN ('debit', 'credit')),
    amount_cents bigint  NOT NULL CHECK (amount_cents > 0),
    PRIMARY KEY (entry_id, position)
);

CREATE INDEX journal_lines_account ON journal_lines (account);

-- At commit, every entry has exactly `line_count` lines and debit equals credit. Because `line_count` cannot change,
-- this also prevents adding lines to an existing entry later.
CREATE FUNCTION journal_entry_balanced() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    entry    uuid;
    balanced boolean;
BEGIN
    IF TG_TABLE_NAME = 'journal_entries' THEN
        entry := NEW.id;
    ELSE
        entry := NEW.entry_id;
    END IF;
    SELECT count(l.*) = e.line_count
           AND sum(l.amount_cents) FILTER (WHERE l.side = 'debit')
               = sum(l.amount_cents) FILTER (WHERE l.side = 'credit')
      INTO balanced
      FROM journal_entries e
      JOIN journal_lines l ON l.entry_id = e.id
     WHERE e.id = entry
     GROUP BY e.id;
    IF balanced IS NOT TRUE THEN
        RAISE EXCEPTION 'journal entry % is not balanced', entry USING ERRCODE = 'check_violation';
    END IF;
    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER journal_entries_balanced
    AFTER INSERT ON journal_entries DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION journal_entry_balanced();

CREATE CONSTRAINT TRIGGER journal_lines_balanced
    AFTER INSERT ON journal_lines DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION journal_entry_balanced();

CREATE FUNCTION journal_immutable() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'postings cannot be changed or deleted (% is not allowed)', TG_OP
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER journal_entries_immutable
    BEFORE UPDATE OR DELETE ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION journal_immutable();
CREATE TRIGGER journal_entries_no_truncate
    BEFORE TRUNCATE ON journal_entries
    FOR EACH STATEMENT EXECUTE FUNCTION journal_immutable();
CREATE TRIGGER journal_lines_immutable
    BEFORE UPDATE OR DELETE ON journal_lines
    FOR EACH ROW EXECUTE FUNCTION journal_immutable();
CREATE TRIGGER journal_lines_no_truncate
    BEFORE TRUNCATE ON journal_lines
    FOR EACH STATEMENT EXECUTE FUNCTION journal_immutable();

-- The chart of accounts can only be reset while nothing is posted (see migration 0014).
CREATE OR REPLACE FUNCTION accounts_in_use() RETURNS boolean
LANGUAGE sql STABLE AS $$ SELECT EXISTS (SELECT 1 FROM journal_lines) $$;

-- The type of an account with postings cannot change: it decides where the balance appears.
CREATE FUNCTION accounts_type_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.account_type IS DISTINCT FROM OLD.account_type
       AND EXISTS (SELECT 1 FROM journal_lines WHERE account = OLD.number)
    THEN
        RAISE EXCEPTION 'the type of an account with postings cannot be changed' USING ERRCODE = 'restrict_violation';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER accounts_type_locked
    BEFORE UPDATE ON accounts
    FOR EACH ROW EXECUTE FUNCTION accounts_type_guard();
