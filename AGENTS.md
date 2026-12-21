# Working on AgentCarousel

When changing how AGC proposes, reviews, scores or verifies tests, start with the [assurance walkthrough](docs/assurance.md) and the [code map and focused regression tests](docs/assurance-code-map.md). For a quick lookup, run `agc robots lookup NAME` with a function name or file path. Add `--show` to read just one mapped range. Follow the claim from the original instruction to the recorded observation. Check both a passing example and a failure that the change must catch.

## Use the robots interface

Keep new machine-readable and agent-specific commands and their flags under `agc robots`. Leave the human workflow and existing scripting options compatible. See the [robots reference](docs/robots.md). Use the binary built from the current checkout.

## Keep the assurance code map current

Every coding agent, including delegated agents and agents in linked worktrees, must update [docs/assurance-code-map.md](docs/assurance-code-map.md) in the same change that adds, changes or removes an assurance capability. This includes discovery, review, execution, scoring, comparison and evidence verification. Update affected references when moving or renaming a function, record or regression test, even if behavior stays the same.

Follow the [maintenance checklist](docs/assurance-code-map.md#maintaining-this-map). Check line ranges with `agc robots map` and refresh shifted ranges with `--write`. Include this requirement in delegated work. Before marking the task complete, verify the combined change includes the map update and report which checks ran.
