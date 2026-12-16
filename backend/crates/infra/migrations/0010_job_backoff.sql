-- Backoff of a single job (E05-09): the delivery of documents to partners waits longer between attempts than the
-- default policy of the queue. NULL means the policy of the queue.
ALTER TABLE jobs
    ADD COLUMN backoff_base_secs double precision CHECK (backoff_base_secs >= 0),
    ADD COLUMN backoff_max_secs  double precision CHECK (backoff_max_secs >= 0);
