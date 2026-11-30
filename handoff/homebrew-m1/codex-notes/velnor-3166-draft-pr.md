## Summary

Generate musl Linux release jobs that use the repository's pinned Zig and cargo-zigbuild for both supported architectures. This gives velnor-ci and velnor-gen static release binaries on x64 and ARM64 and checks the architecture-specific tool locks before emitting a workflow.

## What ships

- Musl Linux jobs install the applicable mise pins and run `cargo zigbuild`. GNU Linux and macOS retain their native build paths.
- Generation validates Zig and cargo-zigbuild requests and applicable checksummed prebuilt entries for each runner that uses them, including additional locked artifacts.
- The root release workflow and affected samples were regenerated. The security fixture in the recorded root sample remains byte-identical to its source. Pinned Betterleaks reported zero findings on the snapshot and detected both out-of-scope synthetic positive controls. [Fixture decision](https://github.com/tailrocks/velnor-new/issues/3369)

## Verify locally

Exact precommit snapshot `7ed98b0fa7326087050242cb65ab46f61b065f44`, tree `4889451cc8afdd325eeed9f095576223f9d3327a`. The release check, sample lint, formatting, Alint, Clippy, and the prescribed Nextest selectors passed. The generator CLI selector passed 3 tests, the tool-lock/golden/drift selector passed 23, and the BuildPath selector passed 1. Independent test review approved 35 scoped passes and the prior red mutations on identical Rust and fixture inputs. The existing drift test passed in isolation and with the serial selector after a parallel timeout, with unchanged deadlines.

The first hosted run exposed two stale sample assertions. The refreshed recorded sample uses Rust 1.100.0 and includes the known hidden CLI declaration and its integration assertion. The two corrected tests passed locally, and independent mutation checks verified that unexpected flag occurrences and a mismatched recorded pin still fail. [Sample verification decision](https://github.com/tailrocks/velnor-new/issues/3376)

For each row below, a fresh Ubuntu 24.04 container verified the job's pinned mise binary checksum, ran `mise install --locked`, resolved Cargo to `mise/command-wrappers/bin/`, then executed the generated target setup, build and pack with `VELNOR_COMMIT` set to the exact snapshot. The build command was:

```sh
mise exec -- rustup target add "$target"
mise exec -- cargo zigbuild --profile release-tools --locked --manifest-path Cargo.toml \
  --package "$binary" --bin "$binary" --target "$target" --target-dir target
mise exec -- cargo clean --target-dir target
```

The clean was performed after packing the cold archive. It preserved the private MBX store before replaying the same generated build. The separate cold and replay MBX reports passed the four-job check. [Cold/replay decision](https://github.com/tailrocks/velnor-new/issues/3368)

| Job | Cold bytes stored | Replay lookups | Replay hits |
| --- | ---: | ---: | ---: |
| `build-velnor-ci-linux-x64` | 435461491 | 186 | 186 |
| `build-velnor-ci-linux-arm64` | 433069394 | 185 | 185 |
| `build-velnor-gen-linux-x64` | 233301819 | 114 | 114 |
| `build-velnor-gen-linux-arm64` | 239185347 | 116 | 116 |

All four cold executables reported the snapshot SHA. `readelf` confirmed the expected X86-64 or AArch64 machine and no `INTERP` or `NEEDED` entries. The one inherited blank line at EOF in the raw Nextest sample matches the recorded root input.

The [manual CI run](https://github.com/tailrocks/velnor-new/actions/runs/46344023470) passed Rust, Required and Cache on signed head `6b4d00aae89eac19c54cf74f0b51e922aaa00944`. It selected the full workspace with `all()`; passing case counts include velnor-gen (2,389), velnor-model (13), velnor-release (183), velnor-render (20) and velnor-rust (9). The two refreshed sample checks passed in that run. [Hosted verification decision](https://github.com/tailrocks/velnor-new/issues/3367)

Closes #3166
