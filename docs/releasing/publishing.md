# Publishing

How a release reaches crates.io: the workspace publish command, the resume script, rate limits, the
first release and Trusted Publishing, new crates and crate ownership.

Owning crates: workspace root, `scripts/ci/publish-remaining.sh`, `.github/workflows/release.yml`

Read when: publishing a release, resuming one that stopped part-way, or adding a new publishable
crate.

```bash
cargo publish --workspace --locked
```

Cargo 1.90 or newer publishes the workspace members in dependency order and waits for each to appear
in the index before publishing its dependents. Members with `publish = false` are skipped;
`--exclude <SPEC>` leaves a further package out. `cargo --version` should show 1.90 or newer.

`scripts/ci/publish-remaining.sh` wraps this for a release that stops part-way (a rate limit, a lost
token): with no flags it prints every publishable package whose version the crates.io index does not
list yet; `--publish` runs `cargo publish --locked` for exactly those packages, and exits 1 with the
remainder and cargo's retry time when the registry refuses, so re-running it resumes. `--no-verify`
and `--dry-run` pass through to cargo for the workspace packages. The standalone
`plugins/clean-signals-frust` package (excluded from the root workspace) is enumerated separately
and published last, always with cargo's verification build, after every workspace package is on the
index; a dry run reports it as not verifiable instead (its `frust-ui` dependency resolves from the
registry).

### Rate limits

crates.io limits publishing (read from crates.io's published source on 2026-10-02; re-check before
each release, since the limits can change):

- New crates: a burst of 5, then one per 10 minutes.
- New versions of existing crates: a burst of 30, then one per minute.
- The limits can be raised by writing to help@crates.io.

A first release of the whole workspace creates every crate and therefore hits the new-crate limit. A
version that is on crates.io cannot be uploaded again, so after a stop wait the stated time and
publish only what is still missing: re-run with `--exclude <crate>` for each crate already
published. Do not change the version to get around a stop.

### First release and Trusted Publishing

The first release of a crate is published from a maintainer's machine with an API token (`cargo
login`), because crates.io can only configure Trusted Publishing for a crate that already exists.
After a crate exists, its settings on crates.io name this repository, the workflow `release.yml` and
the environment `release`; from then on pushing a tag `vX.Y.Z` runs `.github/workflows/release.yml`:
`verify` checks that the tag names the workspace version, that the licence copies are in sync and
that every package builds as published; `publish` exchanges the GitHub OIDC identity for a
short-lived token (`rust-lang/crates-io-auth-action`, 30 minutes) and runs
`scripts/ci/publish-remaining.sh --publish --no-verify`, retrying a minute apart while it stops on
the update rate limit (every workspace package takes about 20 minutes); a run that fails anyway —
its token lapsed, say — is re-run and resumes. `github-release` then creates the release with
generated notes.

### New crates

The tag run publishes every existing crate; `publish-remaining.sh` then exits 3 with a stderr block
beginning `new crates (need a maintainer's first publish from the tag):`, naming each
`<name>@<version>`, and the `publish` job fails with an error annotation. For each, from a `vX.Y.Z`
checkout, the maintainer:

1. publishes it with `cargo publish -p <crate> --locked` (its dependencies are already on the
   index);
2. configures the Trusted Publisher on crates.io: repository `frust-rs/frust`, workflow
   `release.yml`, environment `release`;
3. adds the owners team: `cargo owner --add github:frust-rs:owners <crate>`.

Then re-run the failed `publish` job so `github-release` runs.

A release that carries a crate absent from crates.io stops at this step and needs the first
publish, a crate being published before any crate that depends on it.

The exception is a new crate that a crate already on the index depends on (`frust-coretext`, needed
by `frust-engine`; `frust-text-raster`, an optional dependency of `frust-ui`). The script leaves it
out of the batch, so the batch's `cargo publish` fails for the dependent crate and the script exits
1, not 3. Such a crate therefore has to be on the index before the batch runs, together with any of
this release's crates it depends on that are not yet there at this version (`frust-text-raster`
depends on `frust-coretext`, `frust-scene` and `frust-text`, and through `frust-text` on
`frust-paths`); then steps 2 and 3 apply to it as to any new crate. No release has exercised this
order yet, so dry-run it first.

### Ownership

Crate ownership is held by the `frust-rs` GitHub organisation's `owners` team. New crates are given
to that team after their first publish (`cargo owner --add github:frust-rs:owners <crate>`), so that
no single person is the sole owner.
