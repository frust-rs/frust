# frust-assets

Run-time access to the assets the `frust` tool bundles with a Frust app. An asset is addressed by its key, the project-relative path it was declared with (`images/logo.png`): load its bytes, list every key, check that one exists, or get a real file or directory path for code that needs one. It is a leaf crate whose only `frust-*` dependency is `frust-paths`.

Applications reach it as `frust::assets`; only framework crates and plugins depend on this crate directly.

Documentation: <https://frust.dev>. Source: <https://github.com/frust-rs/frust>.

## License

Licensed under `MIT OR Apache-2.0`, at your option. See `LICENSE-MIT` and `LICENSE-APACHE` in this directory.
