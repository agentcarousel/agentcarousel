-- Local inference v1. This index contains no prompts, responses or verdicts.
CREATE TABLE IF NOT EXISTS inference_plans_v1 (
    run_id TEXT PRIMARY KEY NOT NULL,
    plan_sha256 TEXT NOT NULL CHECK(length(plan_sha256)=64),
    planned INTEGER NOT NULL CHECK(planned BETWEEN 1 AND 4096),
    repetitions INTEGER NOT NULL CHECK(repetitions>0),
    filtered INTEGER NOT NULL CHECK(filtered>=0)
);
CREATE TABLE IF NOT EXISTS inference_tests_v1 (
    run_id TEXT NOT NULL REFERENCES inference_plans_v1,
    position INTEGER NOT NULL CHECK(position>0),
    test_id_sha256 TEXT NOT NULL CHECK(length(test_id_sha256)=64),
    PRIMARY KEY(run_id,position),
    UNIQUE(run_id,test_id_sha256)
);
CREATE TABLE IF NOT EXISTS inference_trials_v1 (
    run_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    repetition INTEGER NOT NULL CHECK(repetition>0),
    mode TEXT NOT NULL CHECK(mode IN ('instructions','simulated','real')),
    PRIMARY KEY(run_id,position,repetition,mode),
    FOREIGN KEY(run_id,position) REFERENCES inference_tests_v1
);
CREATE TABLE IF NOT EXISTS inference_calls_v1 (
    call_id TEXT PRIMARY KEY NOT NULL,
    job_id TEXT,
    run_id TEXT,
    position INTEGER,
    repetition INTEGER,
    mode TEXT,
    attempt INTEGER CHECK(attempt>0),
    stage TEXT NOT NULL CHECK(stage IN ('inventory','reader','designer','generator','judge','runtime')),
    workload TEXT NOT NULL CHECK(workload IN ('synthetic','unknown')),
    source TEXT NOT NULL CHECK(source IN ('reserved','unverified','mock')),
    cli_version TEXT NOT NULL,
    started_utc TEXT NOT NULL,
    requested_model TEXT,
    model_digest TEXT,
    temperature REAL,
    seed INTEGER,
    context_tokens INTEGER CHECK(context_tokens>0),
    max_tokens INTEGER CHECK(max_tokens>0),
    outcome TEXT NOT NULL CHECK(outcome IN ('response','truncated','incomplete','invalid','failed','cancelled','model_mismatch')),
    elapsed_ns INTEGER CHECK(elapsed_ns>=0),
    input_tokens INTEGER CHECK(input_tokens>=0),
    output_tokens INTEGER CHECK(output_tokens>=0),
    total_ns INTEGER CHECK(total_ns>=0),
    load_ns INTEGER CHECK(load_ns>=0),
    prompt_ns INTEGER CHECK(prompt_ns>=0),
    decode_ns INTEGER CHECK(decode_ns>=0),
    CHECK((run_id IS NULL AND position IS NULL AND repetition IS NULL AND mode IS NULL AND attempt IS NULL)
       OR (run_id IS NOT NULL AND position IS NOT NULL AND repetition IS NOT NULL AND mode IS NOT NULL AND attempt IS NOT NULL)),
    FOREIGN KEY(run_id,position,repetition,mode) REFERENCES inference_trials_v1
);
CREATE INDEX IF NOT EXISTS inference_by_trial_v1
    ON inference_calls_v1(run_id,position,repetition,mode,attempt);
CREATE INDEX IF NOT EXISTS inference_by_model_v1
    ON inference_calls_v1(workload,source,model_digest,stage,started_utc);

-- One row per planned trial, even if no call was captured. These are coverage
-- counts. They do not establish that a trial started or that a test passed.
CREATE VIEW IF NOT EXISTS carousel_trials_v1 AS
SELECT t.run_id AS spin_id, t.position, t.repetition AS rotation, t.mode,
       CASE WHEN count(c.call_id)>0 AND min(c.workload)='synthetic'
                 AND max(c.workload)='synthetic' THEN 'synthetic' ELSE 'unknown' END AS workload,
       0 AS operational_eligible,
       count(c.call_id) AS indexed_calls,
       count(DISTINCT c.attempt) AS attempts_with_calls,
       count(c.input_tokens) AS calls_with_input_tokens,
       count(c.output_tokens) AS calls_with_output_tokens
FROM inference_trials_v1 t LEFT JOIN inference_calls_v1 c
USING(run_id,position,repetition,mode)
GROUP BY t.run_id,t.position,t.repetition,t.mode;
