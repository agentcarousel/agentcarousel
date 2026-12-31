-- Optional diagnostics. Neither name hashes nor catalog checks attest execution.
CREATE TABLE IF NOT EXISTS inference_identity_v1 (
    call_id TEXT PRIMARY KEY NOT NULL REFERENCES inference_calls_v1,
    requested_sha256 TEXT,
    returned_sha256 TEXT,
    postflight TEXT NOT NULL CHECK(postflight IN ('unchecked','failed','matched')),
    checked_digest TEXT
);
