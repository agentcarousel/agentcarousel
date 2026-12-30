# Start a project and review tests

Start with the [greeting walkthrough](../README.md#quick-start) or try a recorded example in an empty directory. It needs no account, server or project files.

```sh
agc run --offline --example
agc help run
agc help advanced
```

For a skill, run `agc init --dry-run` beside SKILL.md, then `agc init` and confirm the files. Setup counts scripts without running them. For an agent, use `agc scan` or select an entry such as `agc init --framework langgraph --entry agent:graph`. Review local execution separately with `agc trust --target local --show`.

## Bring your own tests

Save this as `tests/greetings.yaml` in the initialized project.

```yaml
name: Greetings
tests:
  - name: Greeting
    input: Say hello.
    expect: {response: Hello!}
```

```sh
agc validate tests/greetings.yaml
agc review --suite tests/greetings.yaml
```

The equivalent JSON is `{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}`. Using `expect.reply` fails validation. Correct the field and retry. Neither command calls a model.

[Seal a suite](authoring.md) to record its revision. A seal grants no permission to run. Use [recorded responses](offline.md) for replay or [preview a configured run](run-planning.md) with `agc run --preview`.
An authored file alone does not supply runnable fixtures.
Use an existing fixture or directory suite for fresh execution.
See [the worked comparison](../README.md#find-the-failure-and-check-the-fix).

## Ask for additions

Only an authorized reviewer should open private previews. Keep them out of shared logs. Use a configured model and an initialized project. With existing tests, use loopback Ollama and inspect the exact destination, sources and test pages.

```sh
agc discover --include-tests --preview --json
```

1. Read every request. To cancel, decline the prompt or stop here. To proceed, replace `--preview` with `--approve-sha256 DIGEST` using the displayed reader hash. Keep the same inputs.
2. Follow the returned `agc discover --resume ID --preview`. Inspect coverage and proposed design inputs. Approve this separate request with its own digest. Reusing the reader digest fails before dispatch.
3. Inspect `agc review`. Check sources, assertions, possible overlaps and conflicts. Accept, edit or reject proposals. Zero additions leave the suite unchanged. Execution and tool grants remain separate.

## Developer reference

[Inventory](../crates/agentcarousel/src/cli/inventory.rs) orders applicable tests from the current project. It includes authored files in tests/ and registered files, matching framework fixtures and pending proposals, or the directory suite. Earlier revisions stay in history. Missing registered files, links, sensitive inputs and unsupported external goldens or environment overrides block reading. Correct the inputs before retrying.

| Input or output | Contract |
| --- | --- |
| Reader preview | With existing tests, omitting `--include-tests` returns guidance without their definitions. With consent, inspect `request.pages` for framework projects or `pages` for directory projects. Each ordered entry has origin, source digest, revision and definition. Up to 256 tests, 262144 bytes per definition, eight per request and 524288 bytes per encoded page. An empty inventory requires no test requests. The separate source reading still needs approval. |
| Page response | Required `coverage` array with exactly one [acknowledgment](../crates/agentcarousel/src/cli/inventory.rs) per test in order. Copy the exact revision and provide a nonblank behavior explanation up to 512 UTF-8 bytes. Neither field has a default. Missing, repeated or changed revisions stop design. Start the reader again after a failed page. The CLI keeps a digest of the approved reading outside the project in the user trust directory. A missing receipt or changed coverage requires fresh review. Acknowledgment cannot prove comprehension. |
| Directory additions | `agc review --preview` displays the merged suite, prior count and decision digest when additions are pending. Use either `--approve-expectations DIGEST` or `--reject-additions DIGEST`. Review again for execution. If the parent, settings, grants or destination changed, reject the stale draft and repeat discovery. |
| Navigation | `agc robots commands carousel` and `agc robots commands run` expose the same arguments and visible aliases. Commands with no aliases return an empty array. Use `agc help advanced` for integration commands. |

For a one-test page with revision R, return `{"coverage":[{"revision":"R","behavior":"Checks a greeting"}]}` with R replaced by the supplied digest. Returning `{"coverage":[]}` rejects that page. The [Rust CLI tests](../crates/agentcarousel/tests/first_visit.rs) exercise both responses with synthetic loopback servers.

```sh
cargo test --frozen -p agentcarousel --test first_visit
```
