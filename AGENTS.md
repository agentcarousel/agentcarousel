# Working on AgentCarousel

When changing how AGC proposes, reviews, scores or verifies tests, start with the [assurance walkthrough](docs/assurance.md) and the [code map and focused regression tests](docs/assurance-code-map.md). Follow the claim from the original instruction to the recorded observation. Check both a passing example and a failure that the change must catch.

## Keep the assurance code map current

Every coding agent, including delegated agents and agents in linked worktrees, must update [docs/assurance-code-map.md](docs/assurance-code-map.md) in the same change that adds, changes or removes an assurance capability. This includes discovery, review, execution, scoring, comparison and evidence verification. Update affected references when moving or renaming a function, record or regression test, even if behavior stays the same.

Follow the [maintenance checklist](docs/assurance-code-map.md#maintaining-this-map). Include this requirement in delegated work. Before marking the task complete, verify the combined change includes the map update and report which checks ran.
