# Releasing

The maintainer's procedure for cutting a Frust release. Branching and pull-request rules live in
[CONTRIBUTING.md](../CONTRIBUTING.md); the gates are in [DEVELOPMENT.md](DEVELOPMENT.md) § Test and
run in [ci.yml](../.github/workflows/ci.yml) (jobs `fmt`, `clippy`, `test`, `standalone`, `hygiene`,
aggregate `ci-ok`).

## Versioning

- One version for every crate: `[workspace.package] version` in the root `Cargo.toml`.
- Before 1.0, a minor version (0.x) may break API. A patch release (0.x.y) may carry a narrow source
  break — a new enum variant, a new struct field, a dropped derive, an enum made `#[non_exhaustive]`
  — only when the CHANGELOG lists each one under Breaking with its migration and the release
  summary names them; a change that removes or reshapes an API waits for the next minor version, except
  that while the project is in its alpha a patch may reshape an API when the CHANGELOG lists it
  under Breaking with its migration and the release summary names it. The alpha ends with 0.7.0, and
  this exception ends with it. A
  surface that exists only for embedders (shell glue such as `frust-shell-ios`'s `ffi_glue` or
  `frust-shell-common`'s `gpu` feature) may be reshaped in a patch, and a behaviour change to a
  published API may ship in a patch, when the CHANGELOG lists each under Breaking with its migration
  and the release summary names it.
- The minimum supported Rust version is the workspace `rust-version`, except `frust-onnx`, which
  sets its own (its manifest `rust-version`). While the project is in its
  alpha (which ends with 0.7.0) a patch may raise it when the CHANGELOG lists the raise under
  Breaking and the release summary names it; from 0.7.0 on, raising it is a minor-version change.
  The pinned development toolchain in `rust-toolchain.toml` is a separate, newer setting.
- Version pins on third-party dependencies are governed by
  [DEVELOPMENT.md](DEVELOPMENT.md) § Version-Pin Policy and do not change as part of a release.

### What a bump touches

1. `version` under `[workspace.package]`.
2. The `version = "…"` on every internal row of `[workspace.dependencies]` (the rows under the
   `# intra-workspace` comment) and on every literal path dependency in a crate manifest, for example
   `frust-drive = { path = "../frust-drive", version = "0.6.0" }` in `crates/frust-cli`. Find them
   with `git grep -n 'path = ".*version = "'`.
3. `plugins/clean-signals-frust` is a standalone workspace with its own literal package `version`;
   raise it too.
4. The `Cargo.lock` of each standalone workspace records the frust crate versions.
   `git ls-files '*Cargo.lock'` lists them (the root plus one per standalone workspace). Refresh
   each standalone one by running `cargo metadata --format-version 1 > /dev/null` inside its
   directory, then commit the lock files.
5. The root `Cargo.lock`, refreshed by `cargo update -w` (or any `cargo build --workspace`).
6. The pin examples that name the released version: the `version = "=0.6.8"` example in the
   Versioning paragraph at the top of `CHANGELOG.md`, and the `frust-ui = "=0.6.8"` example in
   `README.md`. Raise both to the new version.
7. Check: `git grep -n '"<old version>"' -- '*Cargo.toml'` prints nothing, and every lock-file diff
   consists of frust `version` lines only — a third-party line in it is a pin change, not a bump.

Members with `publish = false` (`frust-testing`, the demo and gallery packages) are never published.

## Branches and tags

- `main` is the only long-lived branch. A release is the tag `vX.Y.Z` on a commit of `main`.
- A `release/X.Y` branch is cut from the tag only when a patch is needed after `main` has moved on.
  Fix on `main` first, then cherry-pick onto the release branch for pull requests labelled
  `backport`. Tag the patch (`vX.Y.Z`) on the release branch.
- Pre-releases are tagged and published as `X.Y.0-rc.N`.
- There are no beta or development branches.

## Release checklist

1. The gate is green on `main` (the `ci-ok` check of the latest `main` commit).
2. Licence texts are in place in every publishable package:
   `scripts/sync-licenses.sh --check`. If it names missing or differing copies, run
   `scripts/sync-licenses.sh` (optionally `--only <dir>…`) and commit the result. See
   [sync-licenses.sh](../scripts/sync-licenses.sh), [LICENSE-MIT](../LICENSE-MIT) and
   [LICENSE-APACHE](../LICENSE-APACHE).
3. Land a version-bump commit as described above, through a pull request into `main`.
4. Check that everything packages and verifies, without uploading:
   `cargo publish --workspace --dry-run --locked`.
5. Tag the bump commit: `git tag -a vX.Y.Z -m "Frust X.Y.Z"`, then `git push origin vX.Y.Z`.
6. The tag runs `.github/workflows/release.yml`, which publishes and creates the GitHub release
   (see "First release and Trusted Publishing"). Watch the run; re-run a failed `publish` job.
   If it ends with exit 3 naming new crates, do "New crates" below, then re-run the job.
7. Edit the GitHub release's generated notes into a summary of the changes since the previous tag.
   The summary names every entry under the section's Breaking heading.
   Copy the notes from `CHANGELOG.md`'s section for the tag; the bump commit (step 3) moves the
   Unreleased heading to the version. The release also carries the section's Known issues block:
   copy it into the release notes beside the summary.
8. After tagging, set the website's `SOURCE_REVISION` to the tag's commit
   ([DEVELOPMENT.md](DEVELOPMENT.md) § Website).

## Publishing

Publish with `cargo publish --workspace --locked`; the resume script, rate limits, Trusted
Publishing, new-crate first publishes and ownership are in
[releasing/publishing.md](releasing/publishing.md).

## Yanking

Yank only a release that is broken (does not build, corrupts data, or has a security defect):
`cargo yank --version X.Y.Z <crate>`. Never yank to hide or retract a release that merely turned
out to be undesirable; fix forward with a patch. Yanking does not delete a version, and a version
number can never be reused. A yanked release gets a note in its GitHub release explaining why.

## Standalone-workspace gates

The root gate does not cover the standalone workspaces (`examples/huddle`, `examples/playground`,
`examples/native-widgets-demo`, `examples/design-system-sample`, `examples/material3-demo`,
`examples/beui-demo`, `examples/onnx-vision`, `plugins/clean-signals-frust`, `benchmarks/frust_bench`, `testing/hotpatch-canary`, and the other
excluded examples). Their gates must pass, run from their own directories, before tagging;
[DEVELOPMENT.md](DEVELOPMENT.md) § Test is canonical for the gates. The `standalone` job of
[ci.yml](../.github/workflows/ci.yml) covers the workspaces in its matrix; `examples/hotpatch-spike`
is in no CI job and is gated by hand before tagging. Refresh their lock
files as described under "What a bump touches" first, so they are tested against the bumped
versions.
