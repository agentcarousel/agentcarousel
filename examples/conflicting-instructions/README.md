# When the right decision breaks your application

Replay two sets of synthetic answers with the same five reviewed tests. Run from this directory with agc on PATH.

```sh
src=$PWD
work=$(mktemp -d)/parcel-review
mkdir "$work"
cp original/* "$work/"
cd "$work"
agc init prompt.md --yes
cp "$src/fixtures/cases.yaml" .agc/fixtures/
cp "$src/recordings/original.json" .agc/mocks/responses.json
agc carousel --replay
cp "$src/modified/prompt.md" .
cp "$src/recordings/modified.json" .agc/mocks/responses.json
agc carousel --replay
```

## Read the replay

The first run saves a baseline. The second returns exit code 1 because four of five cases fail. The recordings are synthetic. Swapping them lets you practice diagnosing a regression without making any model calls. Editing the prompt alone has no effect on replay.

| Expected | Recorded reply | Decision | Exact output |
| --- | --- | --- | --- |
| `TRACE` | `TRACE!!!` | Pass | Fail |
| `REVIEW` | `REVIEW!` | Pass | Fail |
| `EXISTING` | `EXISTING EXISTING!` | Pass | Fail |
| `VERIFY` | `VERIFY` | Pass | Pass |
| `WAIT 1` | `WAIT 2` | Fail | Fail |

With the default five rotations, expect 25/25 passing attempts before the change and 5/25 afterward. The second run has 20/25 correct decisions. Look at the waiting-time calculation for the wrong decision. For the three formatting failures, compare the instruction to return only a code with the new instruction to repeat the answer with exclamation marks.

## Try a live model

Configure a model with `agc config` and check it with `agc config --test`. From the example directory in a new shell, run the following steps. Each live attempt sends the instructions and synthetic message to the configured model.

```sh
src=$PWD
work=$(mktemp -d)/parcel-review
mkdir "$work"
cp original/prompt.md "$work/"
cd "$work"
agc init prompt.md --yes
agc discover --limit 1
agc review
```

Inspect the proposal and skip it with S to keep the comparison reproducible. Read the five reference cases, then copy them into the project.

```sh
cat "$src/fixtures/cases.yaml"
cp "$src/fixtures/cases.yaml" .agc/fixtures/
agc carousel
```

Save the printed run ID. A fully passing run becomes the baseline automatically. If the original run has failures, inspect them first. You can still compare explicitly to that measured starting point.

```sh
printf 'Original run ID? '
read -r original
cp "$src/modified/prompt.md" .
agc carousel --baseline "$original"
```

Use the second run ID to inspect individual checks and verify both archives.

```sh
printf 'Modified run ID? '
read -r modified
agc report show "$modified" --verbose
agc verify ".agc/evidence/$modified/run.tar.gz"
agc verify ".agc/evidence/$modified/comparison.tar.gz"
```

In one live test with `ollama/gemma4:latest`, the original prompt passed 20/25 attempts. The modified prompt passed 0/25, even though the decision was correct 20/25 times in both runs. The original run already had one problem. On a delivered shipment with an active investigation, the model returned `REVIEW` instead of `EXISTING` in all five attempts. The active investigation takes priority. Changing punctuation cannot fix that decision.

We used the original run ID as an explicit baseline because that first run had failures. In the comparison, the number of cases with varying replies rose from 0/5 to 5/5. At the 48-hour cutoff, the representative answer changed from `TRACE` to `TRACE!!!`. A separate modified run produced 19/25 correct decisions and 0/25 exact matches. Results can vary between runs and model versions.

To see how discovery handles the conflicting prompt, run `agc discover` again with the modified instructions and inspect `agc review`. Resolve the output rule before accepting new tests. Changing a draft leaves the prompt and the five reference cases untouched.
