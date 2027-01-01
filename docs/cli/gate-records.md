# CLI Development Run Records

Run records of procedures documented in the CLI development topics; the procedure itself dates its
run.

Owning crates: `frust-drive`, `frust-cli`

Read when: judging how far a documented CLI procedure has actually been exercised.

## Adding android/ and ios/ to an existing crate

What ran: `cargo check` on the host and `cargo check --target aarch64-linux-android --lib` passed in
both layouts (offline, from a warm cache); the wiring wrote `android/local.properties` and the
symlink, and `frust doctor` resolved both embeddings. What did not run: the Gradle build, `cargo
ndk` packaging, any Xcode build, and any device run.

## Signed iOS builds

2027-01-01, Xcode 27.2, iPhone 13 mini (iOS 27.2) attached, commit `ace0f3226` (before the signing
note was added), a project from `frust create` with signing off in the project.

| Case | Result |
|---|---|
| Team auto-detected; team in `frust.toml`; team from the environment variable; a never-used bundle id; a `--debug` signed build | All signed from a cached wildcard team profile: exit 0, `codesign --verify` ok |
| A never-used id that needs a new profile (associated domains), no Apple account signed in to Xcode | Failed: "No Accounts" and "doesn't include the Associated Domains capability" |
| An unknown team id | Failed: "No Accounts" and "No profiles for" |
| An unregistered device | Not tried |

The originally reported failure was not reproduced as such.
