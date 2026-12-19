# Keep a skill or agent with its tests

A project is a directory with an `.agc/project.toml` file. Keep the application or skill where it already lives. Copy the entire directory, including `.agc/`, to move the tests with it. The names `skills/` and `agents/` are optional.

## Add a skill

From your skill directory, choose the file containing the instructions. If `SKILL.md` links to a separate prompt, select that prompt instead. AGC reads the selected text verbatim.

```sh
agc init --dry-run
agc init
```

For a standalone skill this creates a version 1 project with `instructions = "SKILL.md"`. Confirm a linked prompt if prompted. With a model selected through `agc config`, continue with the following commands.

```sh
agc discover
agc review
agc carousel
```

After a change, repeat `agc carousel` to compare the same tests. To work from recordings instead, add [cases](fixture-format.md) under `.agc/fixtures/` and recorded responses under `.agc/mocks/`. See [Parcel Review](../skills/parcel-review/) for a complete example. Keep golden references in `.agc/golden/` and use project-relative paths in the fixture. Put any scope profile in `.agc/scope.yaml`.

```sh
agc validate
agc eval --runs 5
```

Replay uses recorded responses. In live mode, an inline system message takes precedence over the project's instructions. The run records the digest of the instruction file when used as a fallback. Review fixtures and process commands before running them. A process evaluator executes local code.

## Find an existing skill

Run `agc scan` to see detected skills and agents. Selecting a skill **by name** with `agc init --skill NAME` offers [checks for existing cases](local-agents.md#test-a-standalone-skill). Selecting an **instruction file** with `agc init` sets up the project described above.

## Choose a project

Run these examples from the repository root with `agc` installed.

```sh
agc eval skills/parcel-review --runs 5
agc test skills/ambient-scribe --filter-tags smoke --offline true
agc eval skills/prompt-injection-detector --filter-tags smoke
agc validate agents/parcel-desk
```

With no path, `eval`, `test`, `validate` and `promote` look upward for the nearest project through the repository root. Pass one project directory to select it explicitly. Configuration, fixture references and agent commands resolve from the project root. Explicit `--config`, `--schema` and `--mock-dir` paths start at the invoking directory. Explicit fixture files and ordinary fixture directories retain the legacy working-directory behavior. From a legacy suite, you can still run `agc eval fixtures/ --mock-dir mocks`.

For a framework agent, [initialize and review the integration](local-agents.md) from its directory before using `agc eval agents/parcel-desk --target local` from the repository root. Approval remains local to that workspace. The [Calendar](../agents/calendar/) example uses `transport = "stdio"` and requires an explicit `--agent-cmd` with live mode.

## Share a project

Keep credentials, private inputs, local settings, trust records and generated runs out of version control. Use synthetic or reviewed fixtures and mocks. Run evidence exports from the project directory so their recorded relative paths resolve.

For a versioned skill bundle, copy the [manifest template](../templates/bundle-manifest-skeleton.json) to `.agc/bundle.manifest.json`. List every file to distribute under `fixtures` or `mocks` with paths relative to the project root. Include the skill, project configuration, instructions, fixtures, checks, golden references and recorded responses. From the project root, run `agc bundle pack .` and `agc bundle verify .`. The archive includes the project manifest and listed files only. Legacy bundles with a top-level manifest retain whole-directory packaging.
