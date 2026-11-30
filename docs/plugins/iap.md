# In-App Purchases

The OpenIAP-based purchase and subscription plugin and its JSON wire protocol.

Owning crates: `frust-iap`

Read when: changing purchases, the listener delivery thread, the Kotlin or Swift hosts, or the JSON
boundary.

## Overview

`iap` is in-app purchases and subscriptions over OpenIAP 3.0.1: Play Billing via the
`openiap-google` Kotlin host on Android, StoreKit 2 via the `FrustIap` Swift glue on iOS, both sides
speaking a JSON-string wire protocol, with purchase outcomes delivered on a registered event
listener rather than as a call's return value.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/iap` | In-app purchases and subscriptions (products, purchases, restore, deep-link to subscription management) over Play Billing (`openiap-google`) or StoreKit 2 (`FrustIap` Swift glue), both speaking OpenIAP 3.0.1; desktop is a v1 deferral, not a capability gap |

## Layer Dependencies

`iap` narrows this to `jni` on Android and `objc2`/`objc2-foundation`/`block2` on iOS, with **no**
desktop dependency at all — its desktop arm is a dependency-free, always-erroring stub rather than a
real backend. Its iOS package also makes it the second plugin (after `camera`) to ship its own Swift
package, and the first whose package declares an **external** SwiftPM dependency (`OpenIAP`,
exact-pinned) rather than only the local `FrustEmbedding` one every other plugin package depends on
— the `ios/FrustEmbedding` symlink `platform_wiring` creates, which each plugin package's own
`ios/<Package>` symlink sits beside.

## Data Flow

- `iap` crosses the Rust↔Kotlin/Swift FFI boundary as JSON strings on both platforms — OpenIAP's own
  serializers on the host side, `serde`/`serde_json` on the Rust side — rather than typed per-field
  calls. A purchase is two-phase: `Iap::request_purchase` only acknowledges that the store accepted
  the request; the actual outcome (`IapEvent::PurchaseUpdated`/`PurchaseError`) arrives later on the
  listener registered via `Iap::set_purchase_listener`, delivered in reported order on the plugin's
  own event-delivery thread — one process-global consumer every store-SDK callback is handed to,
  since both hosts report on the platform main thread (Play Billing's `PurchasesUpdatedListener`;
  OpenIAP's main-actor listener delivery) — never the UI thread and never the thread that called
  `request_purchase`.

## Key Types

| Type | Purpose |
|------|---------|
| `Iap` / `IapError` / `IapEvent` / `IapErrorCode` / `ListenerHandle` | In-app-purchase entry point (stateless, one store connection per process); its error enum (`Store` = a store refusal, `Platform` = a glue/boundary defect — Android tells them apart via a `synthetic` marker field the host JSON can never legitimately carry, iOS via the throw's type); the two purchase-outcome events (`PurchaseUpdated`/`PurchaseError`) delivered on the registered listener; the store-reported failure code carried inside a `PurchaseError`; the drop-to-unregister handle returned by `set_purchase_listener` |
