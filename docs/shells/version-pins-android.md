# Version Pins: Android Embedding

The Android embedding's own Gradle pin (`androidx.window`).

Owning crates: `frust-shell-android`

Read when: bumping `androidx.window` (`window` or `window-java`).

## Version Pins

The pins this unit owns, under [DEVELOPMENT.md](../DEVELOPMENT.md)'s Version-Pin Policy (pins are
LAW; re-run the row's tripwire after touching it, and never run a blind `cargo update`):

| Pin | Why | Tripwire |
|---|---|---|
| `androidx.window:window` and `androidx.window:window-java` 1.5.1 (move together) | Folds and hinges for display features. 1.5.1 is the newest stable release; the 1.6 line is alpha and deprecates the callback adapter used here (`WindowInfoTrackerCallbackAdapter`). `implementation`, not `api`: no `androidx.window` type is public. Size: the arm64 release APK grew 59,714 bytes over all four foldables phases, this dependency included (computed; [gate-records.md](gate-records.md)) | `cargo test -p frust-shell-android --test display_features_kotlin_contract`, which pins both Gradle lines; then a Gradle build and `scripts/testing/android-foldable-poses.sh` on a foldable emulator |
