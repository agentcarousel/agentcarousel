# OSCAL validation stubs

oscal-cli's constraint validation follows each Assessment Results document's import chain
(`import-ap` → assessment plan → `import-ssp` → system security plan) and stops if a link does not
resolve. agc's default `import-ap` (`agentcarousel://fixture-suite`) is a placeholder, so CI exports
with `--import-ap sap-stub.json` and places these two stubs next to the files under test.

The stubs only make the chain resolvable. They are not validated themselves, and nothing in them
affects the constraints checked on the Assessment Results.
