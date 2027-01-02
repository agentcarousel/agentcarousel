# Local SQLite data model

AgentCarousel saves a spin’s result in `runs.run_json`. With separate permission, it can also index the planned trials and individual model calls. Use the saved result for verdicts and the index for measurement coverage.

[Open the full-size diagram](data-model.svg)

![Saved runs link to labels, tags and recovery receipts. An optional plan contains ordered tests and planned trials. Each trial can have many calls. A call can also link to a job and an optional identity record.](data-model.svg)

## Read the links

Solid lines show SQLite foreign keys. Dashed lines show application links. Counts describe valid records in the CLI 0.20.0 layout. Fields marked PK in the same table form one key.

| Link | How to read it |
| --- | --- |
| Reservation → run or plan | A reservation can survive an interrupted spin. History and measurements can use separate files with their own reservations. Never join independent stores on run ID alone. |
| Run → label, tags and recovery receipt | Match `runs.id` to `run_id`. The origins view also matches `started_at`. A missing or stale label gives an unknown workload. A recovery receipt still requires a current external decision. |
| Plan → test → trial | Each position is unique within the spin. Each test ID hash is also unique within the spin. A trial adds a repetition and mode to the position key. |
| Trial → call | The four trial fields and `attempt` are present together or all absent. A discovery call can stand alone. Several calls can share one attempt. |
| Call → identity | With separate permission, one call can have one [identity record](inference-history.md#check-a-model-revision). A matching catalog entry cannot prove which revision served the whole spin. |
| Job → call | Many calls can share a job ID. A missing job receipt leaves completion unknown. |

## Count trials once

In a synthetic spin, two tests × three rotations × one mode give six planned trials. If a generator retries once and a judge runs once for the first trial, that trial can have three calls. The plan still has six trials.

The `carousel_trials_v1` view keeps all six rows even if some have no indexed calls. Zero indexed calls cannot tell you whether a trial ran. A missing token measurement stays unknown. Both views exclude all rows from operational metrics.

See [inference history](inference-history.md) for permissions, field definitions and query examples. The SQLite definitions live in [history](../crates/agentcarousel/src/reporters/history.rs), [reservations and recovery](../crates/agentcarousel/src/reporters/history/reservation.rs), [origins](../crates/agentcarousel/src/reporters/origins.sql), [plans and calls](../crates/agentcarousel/src/reporters/inference.sql), [call identity](../crates/agentcarousel/src/reporters/identity.sql) and [job timing](../crates/agentcarousel/src/reporters/schema.rs).
