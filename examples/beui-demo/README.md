# beui-demo

The `frust-beui` design-system plugin's gallery: twenty pages that show
every ported component interactively — a home page with the upstream
attribution, a Content page for the phone-shaped parts, nine Motion pages (text effects, buttons, controls, selection,
overlays, navigation, surfaces, data, and the WGSL shader backgrounds), three
Agents pages (chat primitives, agent-output panels, the assembled chat app
over a mock streaming driver), four Blocks pages (command surfaces, morphing
tabs and stacks, forms and upload, showcase blocks), a Theming page, and a
GPU Effects page.

A **standalone workspace** (its own `[workspace]` root and `Cargo.lock`,
excluded from the root one — see `Cargo.toml`'s header), shaped like
`examples/material3-demo`: one tree drives the desktop preview and the
generated `android/` and `ios/` host projects. The package is `beuidemo` (no
hyphen) even though the directory keeps one: the crate name is the `.so`/`.a`
leaf the Android and iOS shells load by identifier. The manifest adds a
single non-default `gpu-effects` feature row (see "GPU Effects" below)
forwarding to `frust-beui/gpu-effects`; the default build carries none of it.

## Run

```bash
cd examples/beui-demo
cargo run                # desktop preview
frust run -d <device>    # Android / iOS device or simulator
```

The desktop preview opens a real winit window titled "beUI Gallery".
`frust_beui::install_with_density` runs in `frust::app!`'s `setup` block, so
the app starts themed with beUI's own token tables rather than the
framework's neutral fallback (see "Phones" below for the density). The
window opens at the desktop shell's own default size (800×600 logical px);
set `FRUST_WINDOW_SIZE=<width>x<height>` before running for a roomier
gallery view of the sidebar-plus-content shell, or a width under 720 for the
phone shell.

It gates from its own directory rather than with `-p` from the repo root:

```bash
cd examples/beui-demo
cargo test \
  && cargo clippy --all-targets -- -D warnings \
  && cargo clippy --features gpu-effects --all-targets -- -D warnings \
  && cargo fmt --check
```

## Nav shell

This section is the wide shell, at a layout width of 720 logical px or more;
"Phones" below covers the narrower one. The rail is `frust_beui::components::animated_sidebar` — the catalog's own
motion-driven sidebar, collapsible via the top bar's
Collapse/Expand button. `animated_sidebar` ports upstream's panel-and-menu,
not a labelled-group header slot (see that module's own doc comment), so this
scaffold keeps the rail as one flat, springing list and folds each grouped
page's section into its own label (`Motion · Text`, `Agents · Chat`, ...)
rather than inventing a group-header widget here. `nav.rs`'s module docs carry
the same note; the upgrade to a genuinely grouped rail is future work for
whichever task next touches `animated_sidebar` itself.

Twenty pages, in nav order:

- **Home** — title, upstream attribution (MIT, rev
  `10c283e433a8f4f0ac0736684d4426ab612b9f55`), and a category-overview card
  per section, each linking straight into that section's first page.
- **Content** — the parts a phone screen is built from, in one column at most
  480 logical px wide and centred on a wider window: a hero card over a 2×2
  grid of stat tiles, a grouped list (avatar rows, a pressable counter row, a
  destructive row), chips and every status-badge tone, avatars in three sizes,
  every alert tone (a banner and a dismissible one among them), key-value rows
  and a three-step timeline, every button tone and size, a text field, a
  floating select and a toast trigger. Two chips at the top switch the
  density between Comfortable and Touch (`frust_beui::theme_with_density`,
  pushed through `frust::set_app_theme` with the current brightness kept);
  the light/dark toggle keeps the chosen density.
- **Motion** (9 pages: `text`, `buttons`, `controls`, `selection`, `overlays`,
  `navigation`, `surfaces`, `data`, `shader`) — the 41 motion components with
  every registry variant, plus the five `shader_background` variants on the
  engine's `ShaderQuad` seam.
- **Agents** (3 pages: `primitives`, `panels`, `chat`) — the 17 agent
  components, headlined by the chat app over its mock streaming driver.
- **Blocks** (4 pages: `command`, `morph`, `forms`, `showcase`) — the 22
  blocks, each with the port's premise corrections in its caption.
- **Theming** — the beUI palette across both brightnesses (`BEUI_LIGHT`,
  `BEUI_DARK`), a live light/dark toggle via `frust_beui`'s own
  [`theme_toggle`](../../plugins/beui/src/components/theme_toggle.rs), and a
  Geist/Geist Mono typography specimen. The motion-token visualizer is a
  stub — it names `frust_beui::tokens::motion`'s curve/spring surface without
  wiring a live timeline against it yet.
- **GPU Effects** — the non-default `gpu-effects` feature, live: five 2D/3D
  pairs (`tilt_card`, `wheel_picker`, `cylinder_carousel`, `project_folder`,
  `wallet_card`), each the same component twice — its ordinary 2D path next
  to the true-3D opt-in the feature adds — plus a three-tile
  `shader_background` showcase (unconditional; not behind this feature). See
  "GPU Effects" below.

Content swaps under `frust::motion::switcher::pattern_switcher` with the
`FadeThrough` pattern — non-directional, the idiomatic choice for a
destination change with no spatial relationship. The top bar carries a second,
persistent copy of `theme_toggle` (reachable from every page, not just
Theming) alongside the active page's title.

## Theming today vs. TODO

- **Wired today:** `frust_beui::install_with_density` seeds the beUI theme
  as the app default; every `theme_toggle` instance (top bar, Theming and Content pages)
  flips brightness live through `frust::set_app_theme`, keeping the density
  the Content page's chips chose; every swatch, button, and
  text run on Home/Theming resolves through beUI's own tokens
  (`frust_beui::palette`/`sans_family`/`mono_family`) rather than a literal
  color authored in this crate.
- **TODO:** the motion-token visualizer (Theming page) is a named stub, not a
  live timeline; the nav rail is a flat list rather than a grouped/labelled
  one (see "Nav shell" above); every section page hosts its state in a
  page-local component, so a page starts fresh each time it is opened.

## Phones

The shell follows the layout width, not the target OS: below 720 logical px
(`nav::COMPACT_BREAKPOINT`) a phone shell replaces the rail, so a narrow
desktop window shows it too.

- **Top bar:** a Menu button, the page title and the light/dark toggle, each
  control at least the touch minimum (44 px on Apple targets, 48 px
  elsewhere) in either density.
- **Page list:** the Menu button opens every page in a left `drawer`, grouped
  under the Motion, Agents and Blocks headers as beUI list rows. Choosing a
  page shows it and closes the list; a backdrop tap, Escape and the Android
  back press close it too. The drawer is mounted in the shell's stack, so the
  back press reaches it through a `frust::BackFallback` that claims the press
  only while the list is open; with the list closed, back leaves the app as
  usual.
- **Safe area and keyboard:** the whole shell sits in a `frust::safe_area`
  with `.keyboard(true)`, so the top bar starts below the status bar or notch
  and the page ends above the home indicator, or above the soft keyboard
  while it is open. The page's scroll view then keeps a focused field's caret
  in view, which is what keeps the Content page's text field above the
  keyboard. The Chat page does not scroll as a page: it fills the slot
  (`Page::fills_phone_slot`), so its composer, send button included, sits on
  the slot's bottom edge and the transcript scrolls in the room above it.
- **Density:** Android and iOS start under `Density::Touch`
  (`frust_beui::install_with_density`), every other target under
  `Density::Comfortable`. The Content page's density chips read the live
  theme rather than a state of their own, so they open on whichever density
  the app started with.

Fifteen of the twenty pages still lay out wider than a 390 px phone in
places (fixed-width stages, rows that do not wrap, wide specimens); the
shell's own test records which ones. Content, Agents · Primitives,
Agents · Panels, Blocks · Morph and Theming fit.

## Device gates

Walks of this gallery on real phones, in light and dark. A row is a single
run on the build named below, not a standing guarantee.

2026-11-16, Android: Pixel 5, Android 14, 1080×2340 at 440 dpi, 90 Hz;
`frust build apk --profile --target-platform android-arm64` at `4f82ba9a`.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 1. Touch targets on Content | Pixel 5, Android 14 | PASS | Small button 66×48 dp, list row 56 dp tall, other buttons 48 to 56 dp. Below 48 dp: the page's inline theme toggle (32 dp) and the select (40 dp). |
| 2. OS font size, default and 1.3 | Pixel 5, Android 14 | PASS | beUI text grows and rows wrap, nothing clips or overlaps; button labels fit. The gallery's own headings, page descriptions and top-bar title keep their size. |
| 3. Status and navigation bars | Pixel 5, Android 14 | PASS | Portrait and landscape; landscape is wide enough for the rail shell and clears the display cutout. |
| 4. Keyboard | Pixel 5, Android 14 | PASS | Walked again on 2026-11-17 at `3b33dcdd`. The Content field stays visible while typing. On Chat the whole composer with its send button sits above the keyboard and cannot be dragged under it; the transcript drags and flings above it, keyboard open or closed, from the first turn to the last. A reply is followed at the live edge and the view holds its place when scrolled away; Stop leaves the truncated reply. |
| 5. Toast | Pixel 5, Android 14 | PASS | Appears above the content and the navigation bar; closes from its button. It has no timeout of its own. |
| 6. Scrolling Content | Pixel 5, Android 14 | PASS | Trace over six flings: frame time p50 6 to 11 ms, p95 13 ms, no skipped frame; scene encode 2 to 3.5 ms. |
| 7. Log | Pixel 5, Android 14 | PASS | No panic, no crash and no GPU-effects warning; one process for the whole walk. |
| 8. Navigation | Pixel 5, Android 14 | PASS | All 20 pages open. Back closes the page list; with the list closed it leaves the app from any page. Pages are wider than the phone in places, as listed under "Phones". |
| 9. Draft dialog on Overlays | Pixel 5, Android 14 | PASS | Veto on: back keeps the dialog. Veto off: back closes it with its exit animation. Focus return on: focus goes back to Composer (the keyboard reopens after Discard, not after back). Off: neither returns. |

2026-11-16, iOS: iPhone 13 mini, iOS 27.2, 375×812 pt at 3×, 60 Hz;
`frust build ios --profile` at `4f82ba9a`, driven by an XCUITest runner. The
generated Xcode project built and signed unchanged. `cargo check --target
aarch64-apple-ios` and `--target aarch64-apple-ios-sim` both pass.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 1. Touch targets on Content | iPhone 13 mini, iOS 27.2 | PASS | Small button 66×44 pt, list row 58 pt tall, other buttons 44 to 52 pt. Below 44 pt: the page's inline theme toggle (32 pt) and the select (40 pt). |
| 2. Text size, default and largest standard | iPhone 13 mini, iOS 27.2 | PASS | Largest standard size set with the content-size launch argument. beUI text grows and rows wrap, nothing overlaps; three labels end in an ellipsis (the card's date line, the "Orders" tile label, a list row's email). The gallery's own headings and descriptions keep their size. |
| 3. Notch and home indicator | iPhone 13 mini, iOS 27.2 | PASS | Portrait and landscape; landscape uses the rail shell. |
| 4. Keyboard | iPhone 13 mini, iOS 27.2 | PASS | Walked again on 2026-11-17 at `3b33dcdd`. Same as Android: the Content field stays visible; on Chat the composer and its send button sit above the keyboard, the transcript scrolls above it, a reply is followed at the live edge and Stop leaves the truncated reply. |
| 5. Toast | iPhone 13 mini, iOS 27.2 | PASS | Appears above the content and the home indicator; closes from its button. |
| 6. Scrolling Content | iPhone 13 mini, iOS 27.2 | PASS | Trace over eight flings: frames paced at the 60 Hz period (p95 17 to 18 ms including the wait for the drawable), no skipped frame; scene encode p95 2 ms. |
| 7. Log | iPhone 13 mini, iOS 27.2 | PASS | Device console: no panic and no GPU-effects warning. |
| 8. Navigation | iPhone 13 mini, iOS 27.2 | PASS | All 20 pages open; the page list closes on a backdrop tap and on choosing a page. |
| 9. Draft dialog on Overlays | iPhone 13 mini, iOS 27.2 | PASS | Veto on: a backdrop tap keeps the dialog. Veto off: it closes. Focus return on: focus and the keyboard go back to Composer. Off: neither returns. |

2026-12-03, Android: OnePlus 9 (LE2115), Android 15, 1080×2400; `frust build apk --debug
--target-platform android-arm64` at `94c411cca`, compared with the build that was installed
before the static-text change (installed 2026-12-03 16:07, commit not recorded). Nodes were read
by an accessibility client over adb; TalkBack was off and nobody listened.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 10. Static text of the blocks reaches the accessibility tree | OnePlus 9, Android 15 | PASS | Blocks · Showcase, 122 nodes in both builds. Before: 14 `TextView` nodes with empty text and empty description. After: the same 14 carry `5 files`; `Quarter-finals`, `Semi-finals`, `Grand final`; `You pay, 0.5 ETH`, `You get, 1,560 USDC`, `Rate: 1 ETH ≈ 3,120 USDC`, `Network fee: $0.42`, `Slippage: 0.50%`, `ETA: ≈ 24s`; `Amount, 115`; `$12,480.32`; `404` and the 404 description. No other node changed. Not run: the masonry (its card nodes carried their names in both builds), the non-interactive chip, speech. |

2026-12-03, iPhone: iPhone 13 mini, iOS 27.2, debug build at `94c411cca`, compared with the build
left on the phone from `c86c62b70`. Nodes were read from an XCUITest tree dump of the whole page;
nobody listened to VoiceOver.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 11. Static text of the blocks reaches the accessibility tree | iPhone 13 mini, iOS 27.2 | PASS | Blocks · Showcase. Before: 13 `StaticText` nodes with no label and no value. After: the same 13 carry `Quarter-finals`, `Semi-finals`, `Grand final`; `You pay, 0.5 ETH`, `You get, 1,560 USDC`, `Rate: 1 ETH ≈ 3,120 USDC`, `Network fee: $0.42`, `Slippage: 0.50%`, `ETA: ≈ 24s`; `Amount, 115`; `$12,480.32`; `404` and the 404 description. The other 103 rows are the same in both builds. The project folder is one button, `Brand direction folder`, in both builds, with no separate count node. The system reports the text as the element's label. Seen in both builds and not addressed: every child node of a block reports the block's whole frame, not its own. Not run: speech. |

2026-12-03, Android: OnePlus 9 (LE2115), Android 15, 1080×2400; `frust build apk --debug
--target-platform android-arm64` at `12154412e` (task/fr-10), compared with the `94c411cca` build
that was on the phone, then again at `53dd72cf0` after the bracket and 404 frames, which failed at
`12154412e`, were fixed. Nodes and their screen rectangles were read by an accessibility client
over adb; TalkBack was off and nobody listened. The floating select on Content was also re-run at
both commits: its three option nodes are at the drawn panel (at `53dd72cf0` [45,1770][1035,2071],
below the select at y 1635 to 1748), and a Click on `Team`, `Starter` and `Pro` each closed the
panel and changed the select's label.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 12. Rows of a block have their own accessibility frame | OnePlus 9, Android 15 | PASS at 53dd72cf0 (the bracket and the 404 description failed at 12154412e); masonry cards outside the feed's viewport report a zero-area frame | Blocks · Showcase, page at the top. At 94c411cca, 122 nodes: every node inside a block reported the block's whole frame, one distinct frame per block (two in the prediction market, where `$689` had its own). At 53dd72cf0, 118 nodes; distinct frames among the nodes inside each block: masonry 3 of 16, project folder 6 of 6, bracket 8 of 8, swap 11 of 11, prediction market 12 of 12, wallet card 9 of 9, 404 4 of 4. No node reports its block's whole frame, no node lies outside its block, and outside the masonry none is empty and no two share a frame. Bracket: the tree holds `Quarter-finals`, the four quarter-final cards and the third place card with their own frames where they are drawn, and the two semi-final cards cut to the block's right edge (x 883 to 1035); there is no `Semi-finals` or `Grand final` title node and no `Next round` or `Previous round` node anywhere in the tree. 404: the description is at [45,12583][1035,12635], inside the block ([45,11757][1035,12938]). Masonry: cards 1 and 2 have their own frames inside the feed ([78,942][1001,1673] and [78,1707][1001,2089]); cards 3 to 16 are outside the feed's viewport and report a zero-area frame, all the same one at its bottom edge ([78,2089][1001,2089]). At 12154412e, 121 nodes, the bracket had 10 distinct frames of 11: `Semi-finals` and `Grand final`, which are not drawn inside the block at this page width, reported the block's whole frame, and `Next round` reported [2278,3653][2401,3777], right of the 1080 px screen; the 404 description reported [3,12583][1076,12635], wider than its block; the other five blocks read as they do now. Chip with a Remove button (Content, Chips and badges, at 53dd72cf0): `design` is at [343,1595][520,1730] and `Remove design` at [520,1595][610,1730], side by side across the drawn chip outline (x 344 to 610, y 1614 to 1712 in the screenshot); `mobile` and `beta` read the same way. Observed on this page at 12154412e (at 53dd72cf0 the same was seen on Content after a drag, and for the `Content` row of the page list while it was scrolled off the screen): after the page is scrolled by a drag the nodes keep their old rectangles until something else on the page changes, and a Click on a button whose node is outside the screen (`Advance round`, a row of the page list) returns success and does nothing; with the button on screen the Click works. The page list behaved the same at 94c411cca. Not run: speech, a finger. |
| 12. Rows of a block have their own accessibility frame | iPhone 13 mini, iOS 27.2, 2026-12-04 | PASS | Debug build at `7abc70ddc`, XCUITest dump, VoiceOver on. Blocks · Showcase: no child reports its block's frame (at `94c411cca` all did). Masonry cards 3 to 16 share one zero-height frame at the list's bottom edge. The bracket tree has `Quarter-finals`, four cards, two `Semi-finals` cards clipped to 45 pt and the third place card; it has no `Next round`, `Semi-finals` title or `Grand final` node, and no chevron is drawn at this width. The folder button exposes no children in the dump. The `Max` chip is 7 pt past the ticket's right edge, as drawn. Floating select on Content: opened by a double tap, options at the drawn panel, `Vite` reads disabled, a double tap on `Astro` set the trigger. Not run: speech, a real finger. |
| 12. Rows of a block have their own accessibility frame | macOS 27.2.1 (Apple M4), 2026-12-04 | PASS | Debug build at `7abc70ddc`, accessibility API, windows 1000 and 1400 pt wide. No child of the masonry, folder, bracket, swap, trade ticket, wallet or not found block reports the block's frame (at `94c411cca` all did); child frames lie inside their block and no two share one, except masonry cards 7 to 16, outside the window, which have zero-height frames at the list's bottom edge. At 1000 pt the bracket has no `Next round` node and `Grand final` is clipped to 18 pt; at 1400 pt `Next round` is a 44×44 pt node. Selects: the default one's options are at the drawn panel and AXPress on `Remix` set the trigger; the morph one's are at the drawn rows and VO-Space on `Astro` set the trigger. Seen and not addressed: on Motion · Selection the multi-select's `Remove` chips and the stepper's `Decrease` and `Increase` buttons report their parent's frame. Not run: speech (captions read from the VoiceOver caption panel). |

### Simple screens

2026-12-14, Android: OnePlus 9 (LE2115), Android 15, 1080×2400 at 450 dpi (1 dp = 2.81 px);
`frust build apk --debug --target-platform android-arm64` at `411d53efa`, rows 6 and 9 again at
`fd5df8f21` (the disclosure fix). The phone starts on the Touch set. Sizes are node heights from an
accessibility client over adb; TalkBack was off and nobody listened. Taps and keys were injected
with adb, not a finger.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 1. Card grid | OnePlus 9, Android 15 | PASS | Six cards in one column, each the column's full width. |
| 2. Metrics switch | OnePlus 9, Android 15 | PASS | Input, select, tabs, switch, checkbox in dp. Comfortable: 44, 40, 38, 28, 20. Large: 48, 44, 44, 44, 44. Touch: 52, 52, 52, 48, 48. The caption reads 40, 44 and 52 px for a medium button. |
| 3. Text steps | OnePlus 9, Android 15 | PASS | Touch: 13, 15, 17, 19, 22, 26, 32 px, each line visibly larger. |
| 4. Textarea | OnePlus 9, Android 15 | PASS | Empty: 3 lines, 100 dp. After ten lines typed with Enter: 8 lines, 220 dp, the first three scrolled out; the field's bottom edge sits on the keyboard's top. Seen and already filed: a drag that starts on any field (also the older Content page) focuses it and opens the keyboard (act_000001a2322af4cbhzMoPZl6). |
| 5. Choice group | OnePlus 9, Android 15 | PASS | A tap on Express selects it and the readout follows; the three cards keep their rectangles. Hardware Up keys move the selection and wrap. |
| 6. Disclosures | OnePlus 9, Android 15 | PASS at `fd5df8f21` | The two open and close independently. At `411d53efa` the accessibility tree did not follow a toggle until the page scrolled (act_000001a2761ca3aeSHyLOKYb, fixed). |
| 7. Timelines | OnePlus 9, Android 15 | PASS | Vertical: avatars leading, `Paid` and `On time` badges trailing. The three-step horizontal one fits at this width, so it stays a row; the vertical fallback was not triggered. |
| 8. Tints | OnePlus 9, Android 15 | PASS | Light and dark: each notice row matches the alert and badge beside it. |
| 9. Accessibility tree | OnePlus 9, Android 15 | PASS with two minors | Choice cards: `RadioButton` in a `RadioGroup`, checked follows, a Click selects. Disclosure header: a `Button` whose Click toggles; no expanded state reaches Android (act_000001a2761ca3b3LEb6VaiZ). Textarea: an editable `EditText`, but named by its placeholder, not `Notes`; the `Nickname` field has no name (act_000001a2761caad9wjWzw8hc). Not run: TalkBack speech. |
| 10. OS font size 1.3 | OnePlus 9, Android 15 | PASS | Nothing clipped. beUI parts grow; the page's own headings, captions and card text keep their size. |
| 1 to 8 on desktop, keyboard rows 5 and 6 | Linux desktop | NOT RUN | No display on the Linux host and the desktop rig is gone; the in-process tests cover layout at 390 and 1280 px, the choice readout and the disclosure reveal. |

2026-12-15, iPhone: iPhone 13 mini, iOS 27.3, 375 x 812 pt; debug build from `676280b2b`
(`frust run -d`), driven by an XCUITest runner, not a finger. The phone starts on the Touch set.
Sizes are element frames from the accessibility tree, in points. VoiceOver was switched on for
row 9 and nobody listened.

| Check | Device and OS | Result | Note |
|-------|---------------|--------|------|
| 1. Card grid | iPhone 13 mini, iOS 27.3 | PASS | Six cards in one column in portrait. In landscape the menu becomes a side rail and the column beside it is about 390 pt wide, so the grid stays at one column. |
| 2. Metrics switch | iPhone 13 mini, iOS 27.3 | PASS | Touch: input 48, select 48, tabs 48, switch 48 x 44, checkbox 44 x 44, theme toggle 44 x 44, metric chips 44. The caption reads 48 px for a medium button and 17 px body text. |
| 3. Textarea | iPhone 13 mini, iOS 27.3 | PASS | Empty: 3 lines, 96 pt. After ten lines: 8 lines, 216 pt, the first lines scrolled out, and the field's bottom edge sits on the keyboard's top. The on-screen Return key adds a line. Copy and paste work with Command-A, Command-C and Command-V key events (the phone's clipboard held the copied text); a double tap raised no edit menu, and no other on-screen route to paste was tried. A scroll drag that starts on a field focuses it (act_000001a2322af4cbhzMoPZl6). |
| 4. Choice group | iPhone 13 mini, iOS 27.3 | PASS | A tap selects the card and the readout follows; the three cards keep their frames. |
| 5. Disclosures | iPhone 13 mini, iOS 27.3 | PASS | The two open and close independently, and the revealed content is in the accessibility tree at once, without a scroll. |
| 6. Timelines | iPhone 13 mini, iOS 27.3 | PASS | Vertical: avatars leading, `Paid` and `On time` badges at the trailing edge. The three-step horizontal one fits at 343 pt and stays a row; the vertical fallback was not triggered. |
| 7. Tints | iPhone 13 mini, iOS 27.3 | PASS | Light and dark: each notice row matches the alert and badge beside it. |
| 8. Accessibility tree | iPhone 13 mini, iOS 27.3 | PASS with minors | Choice cards are buttons with the selected trait; iOS has no radio role. The three tabs each report the whole tab row as their frame, and so do the timeline steps (act_000001a278b51eff2Wul7DRR). Disclosure headers carry no expanded state (act_000001a2761ca3b3LEb6VaiZ); the textarea is named by its placeholder (act_000001a2761caad9wjWzw8hc). |
| 9. VoiceOver | iPhone 13 mini, iOS 27.3 | FAIL | Touch to focus, then double tap: a choice card is selected and the theme switch flips once. The same gesture leaves both disclosure headers closed (act_000001a278b51efdXYTUujBf), so reaching revealed content under VoiceOver was not tested. The textarea is in the tree; its activation under VoiceOver was inconclusive. Speech NOT RUN. |
| 10. Largest standard text size | iPhone 13 mini, iOS 27.3 | PASS | Nothing clipped. beUI buttons and chips grow (Menu 79 to 91 pt wide); the page's own headings, captions, card text and the text steps keep their size, as on Android. |
| 11. Reduce Motion | iPhone 13 mini, iOS 27.3 | PASS | On: a frame 0.1 s after the tap shows the disclosure fully open. Off: a frame 0.4 s after the tap is still mid-reveal. Frames are 0.3 s apart, so a very short animation would not be seen. |

Re-check of row 9 after the disclosure fix (iPhone 13 mini, iOS 27.3, debug build from `8c23a507e`,
2026-12-15; VoiceOver switched on in Settings and read back there): **partly fixed.** Touch to focus,
then double tap: the plain header ("Technical details") opens and closes, five times in a row, and
its revealed line is in the accessibility tree at once. The card-style header ("More options") stays
closed in three attempts (act_000001a278f623a697N6SRLl). Choice cards and the theme switch still
activate. Not run: reaching revealed content by swiping, because a horizontal flick from the runner
opens the gallery's side drawer, and under VoiceOver touches then go through the open drawer to the
page behind (act_000001a278f623abwDiOj0d9). Speech NOT RUN.

Second re-check of row 9 (iPhone 13 mini, iOS 27.3, debug build from `99b696d5a`, 2026-12-15, same
method): **PASS, and the card-style failure above is withdrawn.** Both headers open and close on a
VoiceOver double tap, five toggles each, checked in screenshots and in the accessibility tree; each
double tap arrives in frust as one Click on the header's node and is handled. The earlier "stays
closed" result was a wrong check: the tree was searched for the revealed field by the name
"Nickname", and that field is published with no name (act_000001a2761caad9wjWzw8hc), so an open card
looked closed. Not run: reaching revealed content by swiping (act_000001a278f623abwDiOj0d9), and
whether a double tap on the revealed field starts editing (not established). Speech NOT RUN.

## GPU Effects

```bash
cd examples/beui-demo
cargo run --features gpu-effects
```

Compiles the catalog's `gpu_fx` substrate in and turns on the five true-3D
opt-ins the GPU Effects page pairs against their 2D path
(`TiltCardView::gpu_face`, `WalletCardView::gpu_fan`, `WheelPicker::gpu_drum`,
`CylinderCarouselView::gpu_cylinder`, `ProjectFolderView::gpu_fan`). The
default build (`cargo run`, no flag) never compiles `gpu_fx` at
all — the page still shows, with a placeholder in every 3D pane naming this
command.

Compiling the feature in is not the same as rendering 3D: a device is only
reachable once the desktop shell has opened its first surface (beUI keeps the
3D path off on Android and iOS), and `FRUST_BEUI_NO_GPU_FX=1` turns the whole path back off
regardless of the build. Every component already carries that degrade in its
own contract (so a phone, where beUI keeps the 3D path off, renders every
variant's 2D path), so a `--features gpu-effects` build with no reachable device
renders exactly the default build's 2D panes — the GPU Effects page states
which of the three cases the current run is in.

The `gpu_fx` substrate itself is GPU-verified on Vulkan against a T400
(`plugins/beui`'s own `#[ignore]`d cases — see that crate's `gpu_fx` module
docs). This page's own run is owed: the dockur Linux desktop rig this gallery
is otherwise verified on (`run-on-desktop.sh`, which runs the release binary
headless and captures a screenshot) has not yet run the `--features
gpu-effects` build. Metal is expected to behave the same once a Mac runs it —
the substrate reaches the GPU only through `frust::gpu`, which carries no
backend-specific code of its own — but that run is owed too.

## Verifying it

This dev rig is headless — the binary is never run here. `cargo build` (from
this directory) is the runtime check, `cargo check --features gpu-effects`
covers the feature-gated build compiling, and `cargo ndk -t arm64-v8a check`
covers the Android compile; a desktop container (dockur linux-native,
`run-on-desktop.sh`) runs `cargo run` (and, for the GPU Effects page,
`cargo run --features gpu-effects`) and captures the screenshot separately.
