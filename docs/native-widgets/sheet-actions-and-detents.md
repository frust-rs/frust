# Native Sheet Actions and Detents

How a plain native sheet's action rows look per role, and how the content-sized detent behaves.

Owning crates: `plugins/native-widgets` (`present/mod.rs`, `present/apple_sheet.rs`,
`present/android_sheet.rs`)

Read when: changing a native sheet's action buttons or `Detent`, or choosing a sheet's detents.

The rest of the sheet contract is in [presentations.md](presentations.md).

## Action Rows

Rows stay where the spec puts them, whatever their role.

| `ActionRole` | iOS/iPadOS | Android |
|--------------|------------|---------|
| `Default` | filled, in the sheet's tint | filled, wearing the tint |
| `Destructive` | filled, system red | filled, theme error colour |
| `Cancel` | tinted, in the sheet's tint | outlined |

On iOS each row is a large-size `UIButtonConfiguration` button with a bold 17 pt title, at least
44 pt tall.

## `Detent::Content`

The default detents are unchanged: `Medium` and `Large`. An app asks for a content-sized sheet with
`SheetSpec::with_detents([Detent::Content])`, alone or beside other detents.

- **iOS 16 and later.** A custom detent whose height is the row stack's fitting height at the
  sheet's width plus the top and bottom insets; UIKit adds the bottom safe area itself. Every layout
  pass measures again and, when the height moved, invalidates the detents. Before there is a width
  to measure at, it is half the maximum.
- **Content taller than the maximum.** The sheet stops at the largest height it can take. The image
  and then the message give way before the buttons. There is no scroll view.
- **Below iOS 16.** It becomes `Medium` and logs once; `SheetSpec::on_detent` reports `Medium`.
- **A sheet with a Frust body.** It has no content height, so it takes `Medium` and logs once.
- **Android.** Treated as `Medium`
  ([`native-sheet-content-detent-android-medium`](../limitations/native-widgets-controls.md)).
- **Drawn sheet** (macOS, Linux, Windows, web). Detents have no effect there:
  [drawn-presentations.md](drawn-presentations.md).

On an iPad in regular width detents are ignored
([LIMITATIONS.md](../LIMITATIONS.md)'s `native-sheet-ipad-regular-width-detents`). What has been
run on a device is in [gate-records-native-views.md](../shells/gate-records-native-views.md).
