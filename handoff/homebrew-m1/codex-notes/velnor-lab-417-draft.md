## Why

The lab dispatch choice values need to remain strings when GitHub parses the workflow YAML.

## What

- Quote the two existing choice values in `.github/workflows/tap-experiment.yml`.

## Proof

- The changed path list contains exactly `.github/workflows/tap-experiment.yml`.
- The zero-context diff has two removed unquoted values and two corresponding added quoted values, as required.
- The prescribed Ruby YAML parser prints `["yes", "no"]`.
- `git diff --check` passed.

## Done when

- [x] Only the named workflow changes.
- [x] The diff contains exactly the four expected lines.
- [x] Ruby parses the two options as strings.

Closes #417
