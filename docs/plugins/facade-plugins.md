# Facade-Tier Plugins: Network Image and Clean Signals

The two facade plugins that reach no OS capability: the network image view and the clean-signals
glue.

Owning crates: `frust-network-image`, `clean-signals-frust`

Read when: changing the image loader, its fetch seam and caches, or the clean-signals component
glue.

## Overview

`clean-signals-frust` is a facade-tier plugin gluing the external `clean_signals` clean-architecture
core into Frust's `Component`/reactive model; it is a standalone workspace excluded from the root
Cargo graph under the standalone-workspace rule (its gate runs from its own directory). Failure text
is app-rendered through the helpers' closures, which is how an app localizes it.

`plugins/network-image` (`frust-network-image`) is a facade-tier network image view: it fetches a
URL over HTTPS (reqwest on rustls/ring with the bundled `webpki-roots` trust store, so no platform
verifier on any target), decodes and fits it off-thread, and caches decoded images in memory and
fetched bytes on disk; the fetch step sits behind an `ImageFetcher` trait so a host can swap the
transport.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/clean-signals-frust` | Facade-tier glue crate binding the `clean_signals` clean-architecture core into Frust's `Component`/reactive model |
| `plugins/network-image` | Facade-tier network image view (`network_image(url)` / `NetworkImageView`): an `ImageLoader` runs memory cache, then disk cache, then a single-flight fetch through the `ImageFetcher` seam (default `ReqwestFetcher`, cap-bounded streaming), then an off-thread decode-and-fit; the view renders placeholder, fade-in image or error slot from a `LoadState`. `NetworkImages::install()` publishes the process-wide loader. Optional `webp` feature |

## Layer Dependencies

`clean-signals-frust` instead depends on the `frust` facade crate — its sole framework dependency —
to bind a `clean_signals` controller into a `Component`'s reactive `Owner`.

`network-image` is a facade-tier plugin like `clean-signals-frust`, with one sanctioned extra edge:
it depends on `frust` (default features off) and on the `frust-paths` leaf for its cache directory,
never `frust-plugin`. Its transport is the only optional part: the default `reqwest` feature gates
`reqwest`/`rustls`/`webpki-roots`, and with it off the crate keeps the `ImageFetcher` seam, loader,
caches and view for a host-supplied fetcher. The rustls config is built explicitly (ring provider,
`webpki-roots`) and handed to reqwest, because reqwest's `rustls-no-provider` mode would otherwise
pull `rustls-platform-verifier` into the TLS path.

## Data Flow

- `clean-signals-frust` wires a `clean_signals` controller into a Frust `Component`'s reactive
  `Owner`, surfacing failures and async state as `View`s; `Component` builds are coarse-grained,
  fully re-running on any tracked-signal write.

## Key Types

| Type | Purpose |
|------|---------|
| `use_controller` / `provide_controller` / `expect_controller` / `use_failure_listener` / `async_view` / `use_interval` | `clean-signals-frust`'s public hooks bridging a `clean_signals` controller into a Frust `Component`'s reactive `Owner`; `async_view<S, T, F, L, D, E>` takes three closures (loading, data, error) each returning any `View<S>` and erases the chosen arm once inside (a generic arm may need `views::<(), _>` because the state type cannot be inferred) |
