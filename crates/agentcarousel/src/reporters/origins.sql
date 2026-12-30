-- Additive quarantine of legacy history. Preserve original bytes and baseline tags.
CREATE TABLE IF NOT EXISTS run_labels_v1 (
    run_id TEXT PRIMARY KEY NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    started_at TEXT NOT NULL,
    workload TEXT NOT NULL CHECK(workload IN ('synthetic','unknown'))
);
CREATE VIEW IF NOT EXISTS history_origins_v1 AS
SELECT r.id, r.started_at, coalesce(l.workload,'unknown') AS workload,
       CASE WHEN NOT json_valid(r.run_json) THEN 'unknown'
            WHEN json_extract(r.run_json,'$.runner_mock_only')=1
              OR json_extract(r.run_json,'$.summary.reliability.source')='fixture' THEN 'fixture'
            WHEN json_extract(r.run_json,'$.runner_offline')=1 THEN 'offline'
            WHEN json_extract(r.run_json,'$.summary.reliability.source')='recorded' THEN 'recorded'
            WHEN json_extract(r.run_json,'$.summary.reliability.source')='fresh' THEN 'fresh'
            ELSE 'unknown' END AS execution,
       0 AS operational_eligible
FROM runs r LEFT JOIN run_labels_v1 l ON r.id=l.run_id AND r.started_at=l.started_at;
