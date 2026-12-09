-- Versioned master data (E04-05): the company (singleton), business partners and articles.
-- Every change creates a new immutable version; the previous one is closed by setting valid_to. A document uses the
-- version that was valid on its document date, so changing master data never alters issued documents (GoBD).
CREATE TABLE masterdata_versions (
    entity_type text        NOT NULL CHECK (entity_type IN ('company', 'partner', 'article')),
    entity_id   uuid        NOT NULL,
    version     integer     NOT NULL CHECK (version > 0),
    valid_from  timestamptz NOT NULL,
    valid_to    timestamptz,
    changed_by  text        NOT NULL,
    -- Display name and sort key.
    title       text        NOT NULL,
    -- Lower-case text of the searchable fields.
    search      text        NOT NULL,
    -- Archived entities stay referenceable by old documents but are hidden from lists and selections.
    archived    boolean     NOT NULL DEFAULT false,
    data        jsonb       NOT NULL,
    PRIMARY KEY (entity_type, entity_id, version),
    CHECK (valid_to IS NULL OR valid_to >= valid_from),
    CHECK (entity_type <> 'company' OR entity_id = '00000000-0000-0000-0000-000000000000')
);

-- At most one current version per entity.
CREATE UNIQUE INDEX masterdata_current ON masterdata_versions (entity_type, entity_id) WHERE valid_to IS NULL;
CREATE INDEX masterdata_current_title ON masterdata_versions (entity_type, lower(title)) WHERE valid_to IS NULL;
CREATE INDEX masterdata_validity ON masterdata_versions (entity_type, entity_id, valid_from);

-- Versions are immutable: the only allowed change is closing the current version (valid_to NULL -> value).
CREATE FUNCTION masterdata_versions_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF OLD.valid_to IS NULL
           AND NEW.valid_to IS NOT NULL
           AND ROW(NEW.entity_type, NEW.entity_id, NEW.version, NEW.valid_from, NEW.changed_by, NEW.title,
                   NEW.search, NEW.archived, NEW.data)
               IS NOT DISTINCT FROM
               ROW(OLD.entity_type, OLD.entity_id, OLD.version, OLD.valid_from, OLD.changed_by, OLD.title,
                   OLD.search, OLD.archived, OLD.data)
        THEN
            RETURN NEW;
        END IF;
    END IF;
    RAISE EXCEPTION 'masterdata_versions is immutable (% is not allowed)', TG_OP
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER masterdata_versions_immutable
    BEFORE UPDATE OR DELETE ON masterdata_versions
    FOR EACH ROW EXECUTE FUNCTION masterdata_versions_guard();

CREATE TRIGGER masterdata_versions_no_truncate
    BEFORE TRUNCATE ON masterdata_versions
    FOR EACH STATEMENT EXECUTE FUNCTION masterdata_versions_guard();
