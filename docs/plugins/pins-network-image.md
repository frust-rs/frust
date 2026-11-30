# Version Pins: Network Image

The reqwest, rustls, webpki-roots and WebP pins behind the network image view.

Owning crates: `frust-network-image`

Read when: touching the TLS or fetch stack of the network image plugin.

## Version Pins

| Pin | Why | Tripwire |
|---|---|---|
| `reqwest 0.13.5` (`default-features = false`; `rustls-no-provider`, `http2`, `stream`) minor | `frust-network-image`'s default `reqwest` feature. `rustls-no-provider` hard-wires `rustls-platform-verifier`, so the crate passes its own `rustls` `ClientConfig` (ring provider + `webpki-roots`) via `use_preconfigured_tls` to keep the platform verifier out of the TLS path; a bump re-checks that | `cargo test -p frust-network-image` (the acceptance suite runs through the real fetcher) + `cargo check --target aarch64-apple-ios-sim -p frust-network-image` + `cargo ndk -t arm64-v8a -P 29 check -p frust-network-image` (ring compiles C, so the plain Android `cargo check` needs `--no-default-features`) |
| `rustls 0.23.46` (`ring`, `std`, `tls12`) / `webpki-roots 1.0.12` minor | The explicit TLS config above; same lockstep with reqwest's rustls line. Both versions are floors, set at the first release clear of the 2026 advisories | same as the `reqwest` row |
| `futures-util 0.3` (direct, std-only, no workspace row) / `sha2 0.10` | `frust-network-image`'s single-flight fetch and disk-cache filenames (`sha256(url)`); `sha2` shares the `frust-oauth-native` row below | `cargo test -p frust-network-image` |
| `image` `webp` feature (opt-in `webp` feature; the `image` pin itself is RENDER-owned) | `frust-network-image`'s WebP decode; off by default, so a WebP URL fails with `UnsupportedFormat` | `cargo test -p frust-network-image --features webp --test decode_webp` |
