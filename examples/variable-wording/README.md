# Five different replies can pass the same checks

The application reads a routing code and a delay from a JSON object. It lets the assistant choose how to explain the next step. The fixture checks the two values the application uses.

Run from this directory with the development CLI on your path. This exercise uses five synthetic recordings and no model. It creates a temporary project and runs the same case once for each recording.

```sh
src=$PWD
work=$(mktemp -d)/parcel-update
mkdir "$work"
cp prompt.md "$work/"
cd "$work"
export AGENTCAROUSEL_HISTORY_DB="$work/history.db"
agc init prompt.md --yes
cp "$src/cases.yaml" .agc/fixtures/
for message in "We can trace it now." "It is time to investigate." "A trace is available." "The waiting period is over." "We can investigate today."
do
  printf '[{"tool":"agent_response","args_match":{"case_id":"parcel-update/cutoff"},"response":"{\\"decision\\":\\"TRACE\\",\\"hours\\":48,\\"message\\":\\"%s\\"}"}]\n' "$message" > .agc/mocks/responses.json
  agc carousel --replay --runs 1
done
```

Each run passes. Replace `48` with `480` in the recorded response and rerun `agc carousel --replay --runs 1`. The hours check fails even though the decision is still correct.

The field checks compare text values. Both the number `48` and the string `"48"` match. The fixture says nothing about the accuracy or tone of the message. To evaluate that too, add a reviewed rubric criterion such as “Explain that a trace is available without claiming one has already started.” Rules leave that judgment pending for a person.

## See five variants in one carousel

From the repository root, run the integration test below. It uses a local simulated provider to supply a different reply on each rotation. It checks that all five responses pass, then tests a wrong value, a missing field and invalid JSON. No API key or hosted model is needed.

```sh
cargo test --locked -p agentcarousel --test portable_projects five_different_explanations
```

Compare this with [an application that reads the whole reply as a routing code](../conflicting-instructions/README.md).
