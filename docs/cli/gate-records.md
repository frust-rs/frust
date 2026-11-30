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
