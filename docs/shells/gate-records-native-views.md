# Gate Records: Native Views, Status-Bar Icons and Sheets

Dated device results for native views after a tab switch, the status-bar icon style and the native
sheet's action rows and detents.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`

Read when: judging what has been run on a device for native-view hiding, the status-bar icon
style or the native sheet's rows and detents, or recording a new run.

## Native views after a tab switch, status-bar icons (Android)

arm64 profile builds of `examples/native-widgets-demo`. Not run: a light theme, three-button
navigation, a second Android phone, any iPhone.

| Date, device | Commit | Check | Result |
|---|---|---|---|
| 2027-01-01, OnePlus 9 (LE2115), Android 15, dark mode | `5955e9141` (before the fix), `a1d27b612` (after) | Controls left drawn after a tab switch | Before: FAIL. One tap from Home to Controls (at its top, no native control in view) left Home's 'Add Favorites' button drawn over it at 1 s and 5 s; the page read 'Live native slots (process): 1, expected at rest here: 9'; one frame followed the tap. After: PASS. Same steps, gone at 1 s and 5 s; a second frame followed the switch frame by 8 ms. Controls scrolled to its button, label, switch and slider, then Dialogs: none drawn over it at 1 s or 5 s; Home shows its button again. The readout is unchanged (1 on Controls; '6, expected 0' on Dialogs). Not run: Controls to Dialogs before the fix |
| 2027-01-01, OnePlus 9 (LE2115), Android 15, dark mode | `288379762` plus a temporary uncommitted toggle in the demo | Status-bar icon style, app's dark theme | PASS: `FollowTheme` light icons, `DarkIcons` dark, `LightIcons` light, `FollowTheme` light, each on the tap, no theme change; navigation handle area pixel-identical in all four screenshots; no missing-native error in logcat |

## Native sheet actions and content detent (iOS)

A scratch demo page, dark theme only on the iPhone, screenshots over `devicectl`, no touch input.
The implementor also saw the same cases in light and dark on an iPhone 18 Pro simulator (iOS 27.2).
Not checked: a real tap, iOS 15 or 16, rotation, Dynamic Type, VoiceOver, `Detent::Content` with a
Frust body, Android at run time.

| Date, device | Commit | Check | Result |
|---|---|---|---|
| 2027-01-01, iPhone 13 mini, iOS 27.2 | `3cf537524` plus the scratch demo page | Action rows and detents | Default detents: a half-height sheet with an empty lower half. `[Detent::Content]`: ends just below the last action. Confirm filled, Cancel tinted, Delete filled red. A 60-line message stops at full height, the message truncated and all three buttons at full height. The sheet's ground is see-through (`native-sheet-ground-see-through-ios-27`) |

### Manual checks not yet run (iOS)

The sheet's action buttons and `Detent::Content`
([sheet-actions-and-detents.md](../native-widgets/sheet-actions-and-detents.md)). The demo's Sheet
page asks for no `Detent::Content`, so the content-sized checks need a scratch page.

- [ ] **Action roles:** UNCHECKED. A real tap on the confirm (`Default`), `Cancel` and
  `Destructive` buttons each reports `SheetOutcome::Action` with that action's id.
- [ ] **Rotation:** UNCHECKED. A `[Detent::Content]` sheet, rotated and rotated back, stays sized
  to its content, with no clipped row.
- [ ] **iOS 15 or 16:** UNCHECKED. The buttons look as above. On iOS 15 `Detent::Content` presents
  as `Medium` and logs once; on iOS 16 it is content-sized.
- [ ] **Larger system text size:** UNCHECKED. The sheet's fonts are fixed point sizes, so its text
  and height should not change, with no clipped row.
- [ ] **Light theme on a device:** UNCHECKED. All three button styles and the text are legible.
- [ ] **Small `Detent::Custom`:** UNCHECKED. A fraction too small for three action buttons: watch
  for clipped rows or a constraint warning in the console.
