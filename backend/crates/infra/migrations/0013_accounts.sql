-- Chart of accounts (E06-01). Account numbers are text: leading zeros are significant (SKR03 0400).
-- Accounts are never deleted (GoBD): an account that is no longer used is deactivated.
CREATE TABLE accounts (
    number       text        PRIMARY KEY CHECK (number ~ '^[0-9]{4,8}$'),
    name         text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    account_type text        NOT NULL
        CHECK (account_type IN ('asset', 'liability', 'equity', 'revenue', 'expense', 'statistical')),
    -- The standard chart the account was imported from; NULL for accounts the user created.
    chart        text        CHECK (chart IN ('skr03', 'skr04')),
    active       boolean     NOT NULL DEFAULT true,
    created_by   text        NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_by   text        NOT NULL,
    updated_at   timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX accounts_name ON accounts (lower(name));

-- Accounts cannot be deleted, and their number, origin and creation cannot be changed.
CREATE FUNCTION accounts_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE'
       AND ROW(NEW.number, NEW.chart, NEW.created_by, NEW.created_at)
           IS NOT DISTINCT FROM
           ROW(OLD.number, OLD.chart, OLD.created_by, OLD.created_at)
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'accounts cannot be deleted or renumbered (% is not allowed)', TG_OP
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER accounts_immutable
    BEFORE UPDATE OR DELETE ON accounts
    FOR EACH ROW EXECUTE FUNCTION accounts_guard();

CREATE TRIGGER accounts_no_truncate
    BEFORE TRUNCATE ON accounts
    FOR EACH STATEMENT EXECUTE FUNCTION accounts_guard();
