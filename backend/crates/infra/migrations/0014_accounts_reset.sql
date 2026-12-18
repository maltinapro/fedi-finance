-- Resetting the chart of accounts (E06-01): as long as nothing has been posted, the whole chart can be deleted, for
-- example to switch from SKR 04 to SKR 03 after a wrong import. Once postings exist, accounts are never deleted (GoBD).
--
-- accounts_in_use() says whether any posting refers to an account. There are no postings yet (E06-02): the posting
-- migration MUST replace this function with a check against its table, otherwise a reset would orphan postings.
CREATE FUNCTION accounts_in_use() RETURNS boolean
LANGUAGE sql STABLE AS $$ SELECT false $$;

-- A DELETE is only allowed inside the reset transaction (`SET LOCAL fedifinance.account_reset = 'on'`) and only while
-- no account is in use. Renumbering, TRUNCATE and deleting outside the reset stay forbidden.
CREATE OR REPLACE FUNCTION accounts_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE'
       AND ROW(NEW.number, NEW.chart, NEW.created_by, NEW.created_at)
           IS NOT DISTINCT FROM
           ROW(OLD.number, OLD.chart, OLD.created_by, OLD.created_at)
    THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE'
       AND current_setting('fedifinance.account_reset', true) = 'on'
       AND NOT accounts_in_use()
    THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'accounts cannot be deleted or renumbered (% is not allowed)', TG_OP
        USING ERRCODE = 'restrict_violation';
END;
$$;
