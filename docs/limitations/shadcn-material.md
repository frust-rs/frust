# Limitations: shadcn and Material design systems

Limits of the shadcn and Material plugin crates.

### `shadcn-hover-overlays-touch-inert` — tooltip and hover-card never open from touch alone

**Observed**: `frust-shadcn`'s `tooltip`/`hover_card` open only through the shared hover latch
(`TooltipHover`, a trigger-rect-plus-open-flag `Rc<Cell<_>>` written from a hover-timing pass, not
an event). Touch input has no hover, so neither component has any path that opens it from touch
(a mouse or trackpad on iOS and Android does hover, and opens them); a
long-press-opens-a-tooltip/hover-card gesture is not modelled.

**Applies to**: `frust_shadcn::tooltip`/`hover_card` with touch-only input on Android, iOS, and any
touch-driven desktop; every other anchored/modal component in the catalog opens on a press and is unaffected.

**Why accepted**: matches shadcn/ui's own upstream behavior (its tooltip/hover-card are hover-only
on the web too); a long-press affordance would be new interaction design, not a port, and is
deferred rather than invented speculatively.

**Evidence**: `plugins/shadcn/src/components/tooltip.rs` module docs ("Touch" section — "Touch has
no hover, so a tooltip never opens on a touch device. Long-press-opens-a-tooltip is not
modelled.").

### `shadcn-select-no-typeahead-fixed-height` — select has no type-ahead and a fixed dropdown height

**Observed**: a v1 gap in `frust-shadcn`'s `select`, named in the component's own source.
Radix's jump-to-typed-match behavior is not ported; `SELECT_MAX_HEIGHT` is a 300px constant rather
than measured from the host's available space (no such measurement reaches a plugin-tier widget
today).

**Applies to**: `frust_shadcn::select` (`combobox` filters as typed, and its 300 px list cap is
upstream's own `max-h-[300px]`).

**Why accepted**: a named, structural v1 boundary at the point in the source it lives (a doc comment
and a named constant), not a gap found by later testing; deferred interaction work with no
upstream-parity requirement forcing it into v1.

**Evidence**: `plugins/shadcn/src/components/select.rs` module docs ("No type-ahead" and
`SELECT_MAX_HEIGHT`).

### `shadcn-radio-group-rejected-arrow-not-announced` — a radio group whose app rejects the value an arrow key reports does not tell assistive technology the focused item moved

**Observed**: an arrow key in `frust_shadcn::radio_group` moves the group's internal roving item at once (`focused_item`, which the focus ring and the semantics focus read) and only *reports* the next value through `on_value_change`; the group never writes its own `value`. The arrow arm asks for a redraw and reports the value; it raises no `request_semantics_refresh`. If the app accepts the value, the rebuild after the event adopts it, returns change flags and the tree is republished with the new selection and focus. If it rejects the value, that rebuild finds the group unchanged and the semantics generation does not move (a handled event and `request_redraw` never move it), so the ring moves on the next paint while the published tree keeps naming the previous item as focused until something else moves the generation: a rebuild with change flags elsewhere in the tree, a repaint or semantics refresh request, or a focus-holder change. Read from the code; no screen reader was run against it.

**Applies to**: apps that veto or clamp the value a `radio_group` reports on an arrow key (a disabled-by-state choice, a confirm step), for assistive-technology users on every platform with an accessibility adapter.

**Workaround**: accept the reported value, or mark the item `disabled` so the arrow skips it.

**Why accepted**: the group is a controlled component whose reports are requests; republishing the semantics focus on a rejected request needs the arm to raise a semantics refresh, which the catalog has not done.

**Trigger for removal**: the arrow arm raises `request_semantics_refresh`, or the semantics focus is read from state the app confirmed.

**Evidence**: (2026-12-16) `plugins/shadcn/src/components/radio_group.rs` (`event`, the arrow arm: `focused_item = next`, `request_redraw`, `request_value`; `semantics`, which reads `focused_item`); `crates/frust-core/src/repaint.rs` (`request_semantics_refresh`); `crates/frust-core/src/app/rebuild.rs` and `app/semantics.rs` (`semantics_generation`).

### `shadcn-control-ladder-under-touch-floor` — every shadcn control height sits below the 44px tap-target floor

**Observed**: `frust-shadcn`'s entire control-height ladder — `HEIGHT_XS`/`HEIGHT_SM`/
`HEIGHT_DEFAULT`/`HEIGHT_LG` (24/32/36/40 logical px, `plugins/shadcn/src/style.rs`) — sits below
the 44px mobile tap-target convention, including `HEIGHT_LG`, the roomiest rung the ladder offers.
There is no larger size to opt into and no density mechanism that widens one.

**Applies to**: every sized control in the 55-component catalog that reads the ladder (button,
input, select trigger, and every component built on them); every platform this crate targets,
touch and pointer alike — the metrics are fixed, not resolved per input modality.

**Why accepted, and permanent by design**: port fidelity to shadcn/ui's exact metrics is a hard
requirement of this external-origin catalog — changing the visual heights is not on the table. The
crate's own charter is "desktop-first, mobile-friendly" (`plugins/shadcn/src/lib.rs`, Charter):
shadcn's metrics are kept as-is, touch *correctness* (press states, scrim taps, scrolling) is
required, a separate mobile design is not, and no density mechanism is invented — deliberately
distinct from the framework's overall mobile-first charter. The ladder is pinned by test
(`control_heights_are_the_shadcn_size_ladder`, which asserts every rung, including `lg`, stays
under the 44px floor), so this cannot regress silently or drift toward "fixed" over time. An
extended-hit-area mechanism — hit-testing beyond a control's visual bounds on touch — was evaluated
and is not cheaply available today: `frust-core`/`frust-widgets` expose no min-target convention or
hit-padding seam a plugin-tier widget could opt into. If one ever lands framework-wide, this catalog
is a natural adopter; that is the remedy path, recorded here rather than invented per-catalog.

**Evidence**: `plugins/shadcn/src/style.rs` (`HEIGHT_XS`/`HEIGHT_SM`/`HEIGHT_DEFAULT`/`HEIGHT_LG`
doc comments and the `control_heights_are_the_shadcn_size_ladder` pinning test);
`plugins/shadcn/src/lib.rs`'s Charter section ("Desktop-first, mobile-friendly").

### `shadcn-sidebar-v1-residuals` — three named v1 narrowings in the shadcn sidebar port

**Observed**: three deliberate v1 gaps in `frust_shadcn::sidebar`, each named in the component's own
source rather than found later:

1. **No mobile sheet fallback.** Upstream swaps the whole panel for a `Sheet` under a 768px media
   query; there is no media/size seam a view can branch on before layout here, so the port is
   desktop-only — a mobile app composes `frust_shadcn::sheet` itself.
2. **No icon-mode tooltips.** `SidebarMenuButton`'s upstream `tooltip` prop shows the label in a
   hover card while the rail is collapsed to icon width; skipped for now (the label still serves as
   the button's accessible name, so a collapsed rail is not mute, just unlabelled visually).
3. **No composed sub-menu disclosure.** The module docs recommend composing `collapsible` with
   `sidebar_menu_button` as the trigger and `sidebar_menu_sub` as the content for a collapsible
   sub-menu, but the demo's attempt found the menu button's own press handling eats the trigger
   press before `collapsible` sees it — the documented composition does not actually toggle, and the
   demo ships its sub-list permanently open instead.

**Applies to**: `frust_shadcn::sidebar` only.

**Why accepted**: (1) and (2) are named, structural v1 boundaries with a documented workaround; (3)
is a composition gap tracked here pending a fix to the button/collapsible press interaction, rather
than a hand-rolled sub-menu special case.

**Evidence**: `plugins/shadcn/src/components/sidebar.rs` module docs ("Not in this port" — mobile
sheet, icon-mode tooltips, sub-menu disclosure); the demo has no composed disclosure for `sidebar_menu_sub`, so the
sub-list is permanently open there.

### `shadcn-anchored-exit-needs-kept-mounted` — a framework-level anchored overlay's exit ramp requires the app to keep it mounted

**Observed**: an `anchored`-host overlay drives its exit ramp from a builder-level `.open(bool)`,
not from mount/unmount — the framework has no seam for keeping a conditionally-mounted view alive
past the rebuild that unmounts it, so an exit animation is only reachable for a host the app mounts
*unconditionally* and toggles closed via `open(false)` (the *kept-mounted pattern*). An app that
instead mounts the host only while its own flag is set and drops it when the flag clears gets the
entrance ramp but no exit — the widget is gone by the next frame, so any in-flight ramp is simply
truncated. This is a framework gap, not a per-catalog one: `frust_shadcn::overlay::anchored`
originated it, `frust_material::overlay::anchored` (a sibling port, ported rather than
depended on) hits the identical gap and cites this same id as "the framework-wide gap it is", and
`frust_beui::overlay::anchored` (an independently-authored third instance of the same shape, not a
port of either) hits it too.

**Applies to**: every component built on any of the three catalogs' `overlay::anchored` host —
shadcn's popover, dropdown/context menu, select, combobox; material's menu
(incl. submenu, and the popup menus of button group, split button and toolbar), dropdown, and the
search view's docked panel; beUI's popover, context menu, citations' preview, morphing search's
panel, and the dropdown panels of select/combobox/multi_select. shadcn's tooltip and hover-card
ride `OverlaySlot`, and neither material's nor beUI's tooltip is built on this host any longer — all
of those float through the framework overlay
portal instead (see `overlay-portal-v1-scope`). Each catalog's `modal` host is unaffected, since its
exit is staged through the navigator's own pop-result/back-press machinery (shadcn, material) or
through `StagedPop`'s own depth-guarded close (beUI) instead of a mount flag.

**Why accepted**: this is the framework-level trade the pattern makes explicit, not an oversight — a
kept-mounted host costs one layout of its content per frame while closed and nothing else, which all
three catalogs accept as the price of a real exit ramp with no framework support for outliving a
rebuild.

**Evidence**: `plugins/shadcn/src/overlay/anchored.rs`, `plugins/material/src/overlay/anchored.rs`,
and `plugins/beui/src/overlay/anchored.rs` module docs ("Mounting, and what an exit animation
costs"/"Mounting, and what an exit costs" — "The framework has no seam for keeping a
conditionally-mounted view alive past the rebuild that unmounts it").

### `shadcn-otp-table-button-api-gaps` — two named API-surface gaps in `table` and `button`

**Observed**: two deliberate v1 narrowings, each named in the component's own source:

1. **`table`'s header/footer are label strings, not views.** `TableView::header`/`footer` take
   `Vec<String>`, since upstream's head/footer cells are markup this port never generalized to
   arbitrary content. A tri-state "select all" checkbox or a sortable-header control therefore
   cannot live in the header row itself — the demo's data-table page fakes one by prepending a
   normal body-styled row instead, at the cost of the header's own chrome and semantics.
2. **`button` has no icon-view slot.** `ButtonSize::Icon`/`IconSm`/`IconLg` size a button to a fixed
   square, but the label is a plain `String` with nowhere to put an icon view — an icon-only button
   (e.g. a row's `⋮` menu trigger) has to fake it with a literal glyph character.

**Applies to**: `frust_shadcn::table` and `button` respectively.

**Why accepted**: each is a named v1 narrowing recorded at the point it was found rather than a
regression; a real fix (view-typed table header/footer cells, an icon-view button slot) is
plugin/framework follow-up work with no caller forcing it in yet.

**Evidence**: `plugins/shadcn/src/components/table.rs`'s header/footer type (`Vec<String>`);
`plugins/shadcn/src/components/button.rs`'s `ButtonView::label: String` field.

### `shadcn-controls-no-tab-stop` — most shadcn controls that take a press are not Tab stops

**Observed**: only `button`, `checkbox`, `radio_group`, `slider` and `switch` answer `Widget::is_focusable` in `plugins/shadcn/src`, and `input`, `textarea` and the control inside `input_group` are stops through the baseline `TextInput` they wrap. The other interactive shadcn widgets own their press and claim focus on a `Down` (`ctx.request_focus()`), but answer no `is_focusable` and hold no focusable child, so Tab and Shift+Tab never stop on them: `select` and the `combobox_trigger` built on it, `toggle`, `toggle_group`, `tabs`, `accordion`, `collapsible`, `carousel`, `input_otp`, `resizable`, `pagination`, `native_select`, `context_menu`, the link `badge`, `input_group_button`, the `sidebar` trigger, `sidebar_menu_button` and menu action, and the choices and action buttons `questionnaire` paints itself. Most paint a focus ring while focused; `carousel` and `context_menu` paint none. A keyboard user cannot reach one by Tab; a mouse or touch press focuses it, and `accordion` and `collapsible` then toggle on Space or Enter while they hold focus. `command` is a stop through its search field, and a `questionnaire` item with a free-text answer through that field. `popover_trigger` (popover, dropdown menu) adds no stop of its own: a trigger built from a shadcn `button` is one. Inside an open `dropdown_menu` the arrows and Enter work only after a press inside the list (its module docs, *Keyboard*).

**Applies to**: keyboard-only desktop and web users of the controls above.

**Workaround**: none in the catalog; a trigger built from a shadcn `button` (a popover or dropdown-menu trigger the app supplies) is a stop.

**Why accepted**: the catalog's charter is desktop-first and mobile-friendly, and per-control opt-ins (an `is_focusable` that is true while enabled, a key arm that activates on Space or Enter, and `PaintCtx::is_focused_for_ring` for the ring) are catalog work no caller has forced yet.

**Trigger for removal**: each control answers `is_focusable` while enabled and activates from the keyboard.

**Evidence**: (2026-12-16) `git grep 'fn is_focusable' plugins/shadcn/src` finds `components/{button,checkbox,radio_group,slider,switch}.rs` only (the `request_focus` calls sit in the listed components' `event` arms); `plugins/shadcn/src/components/accordion.rs` module docs ("Focus and keyboard"); read from the code, no device observation.

### `shadcn-input-dark-fill-not-painted` — `frust_shadcn::input` does not paint shadcn's `dark:bg-input/30` wash

**Observed**: `frust_shadcn::input` wraps the baseline `TextInput` and leaves its background at the theme's `surface` role (shadcn `--background`): it sets neither `TextInputView::background` (which honours a translucent colour) nor `chromeless`, so the dark-mode `input`-tinted wash is not painted and a dark-mode input reads as `surface`, not the upstream tint. The second wrapping gap, the disabled state dimming chrome (50%) and glyphs (38%) by different factors, is recorded in the component's module doc.

**Applies to**: `frust_shadcn::input` (and the fields built on it) in dark mode.

**Why accepted**: catalog work no caller has forced: the input would pass the dark wash through `TextInputView::background`, or go `chromeless` and paint the fill itself as the Material filled text field does (`plugins/material/src/text_field.rs`, *Container fill*). The checkbox and `input_otp` slots paint their own dark fill.

**Trigger for removal**: `input` paints the wash.

**Evidence**: (2026-12-16) `plugins/shadcn/src/components/input.rs` module docs ("`dark:bg-input/30` is not painted"); `crates/frust-widgets/src/textinput.rs` (`TextInputView::background`, `chromeless`).

### `shadcn-components-not-ported` — six upstream shadcn/ui components are not portable as-is, one is deferred

**Observed**: the shadcn/ui v4 registry sweep behind this catalog found seven components with no
port plan, split into two classes:

- **Deferred**: `calendar` — depends on `react-day-picker`; porting it needs its own date-widget
  design plus a new dependency, and version pins are LAW here, so it is deferred rather than rushed.
- **Not portable as-is**, each for a dependency this catalog cannot carry: `menubar` and
  `navigation-menu` (built on Radix primitives with no frust analogue), `form` (built on
  `react-hook-form`), `sonner` (wraps an external toast library), `chart` (wraps `recharts`), and
  `direction` (a Radix RTL context provider with nothing to provide to).

**Applies to**: `frust_shadcn` — these seven names do not exist anywhere in the 55-component catalog.

**Why accepted**: each is a named dependency boundary, not an oversight — every one of the six
"not portable" components is a thin wrapper over a JS-ecosystem library or a Radix-only primitive
with no frust equivalent to port against; `calendar`'s gap is scope (a real date-widget design) and
policy (no drive-by dependency addition), not a dependency wall, so it is the one candidate for a
future round rather than a permanent exclusion.

**Evidence**: the component sweep deferred `calendar` and marked menubar, navigation-menu, form,
sonner, chart and direction as not portable as-is.

### `render-blurred-shadow-corner-collapse` — a per-corner blurred shadow rounds to its largest corner

**Observed**: `Command::BlurredRoundedRect` carries a per-corner `CornerRadii`, but the engine's
blurred-rect primitive (`vello_common` 0.2.0's `BlurredRoundedRectangle`) accepts only one radius.
The compiler collapses the four corners via `CornerRadii::largest()` before encoding, so a shadow behind geometry
with mixed corner radii (e.g. two sharp corners, two rounded) renders with all four shadow corners at
the largest configured radius instead of each corner independently.

**Applies to**: any glow/shadow paint (`ContainerView`'s `glow`, or a direct `PaintScene` caller)
whose `CornerRadii` are non-uniform. The fill, border, and clip paths stay exact per-corner —
`Command::RoundedRect`/`PushClipRounded` both lower every corner individually; only the blur is
affected.

**Why accepted**: the primitive has no per-corner form; matching one would
mean hand-rolling the blur pass rather than composing the existing one. The visual delta is confined
to the soft, low-opacity shadow rather than the crisp geometry, so it shipped as a v1 approximation
alongside the `CornerRadii`/`DashPattern` primitives rather than blocking on it.

**Evidence**: `crates/frust-engine/src/compile/blur_rrect.rs`'s decode of
`Command::BlurredRoundedRect` through `CornerRadii::largest` and its regression test.

### `material-elevation-single-shadow-layer` — M3E's two-layer shadow model collapses to one `ShadowSpec` per level

**Observed**: the Material 3 Expressive reference elevation model pairs a key
shadow (30% alpha, offset = dp/2, blur = dp) with an ambient shadow (15%
alpha, offset = dp, blur = dp*2) at every level. `frust-theme`'s `Elevation`
type contract carries one `ShadowSpec` per `ElevationLevel`, so
`frust_material::elevation()` ships the documented single-layer mapping
instead (`plugins/material/src/tokens/metrics.rs`) — the dp values themselves
match the reference exactly; only the two-layer shadow stack is unexpressible.

**Applies to**: any app using `frust_material`'s baseline elevation table;
the visual softness of a reference-accurate stacked shadow is approximated by
one shadow layer at every level.

**Why accepted**: `Elevation`/`ShadowSpec` is a shared `frust-theme` contract
also used by Cupertino and shadcn — widening it to a shadow list is a
cross-catalog type change, not something the port took on speculatively. The dp table itself is exact; only the shadow decomposition is
narrowed.

**Evidence**: `plugins/material/src/tokens/metrics.rs` (module doc's two-layer
model description and the single-`ShadowSpec` `elevation_level` constructor).

### `material-refresh-no-hold-offset-during-refresh` — `ScrollView` has no seam to pin scroll position while a pull-to-refresh is in flight

**Observed**: `frust_material::refresh_indicator` overlays the pull indicator at its resting offset
via paint-time compositing (`PaintScene::push_transform`) rather than by holding the underlying
scroll content there, because `frust::ScrollView`'s public API has no "pin the offset until
released" affordance — its own release-settle always eases back to the clamped edge once the
pointer lifts, independent of whatever a wrapping widget is doing. The reference instead ties the
pulled content's held position to the same controller driving the indicator, so upstream's content
visibly stays pulled down for the whole refresh; this port's content is free to settle and scroll
normally underneath the overlaid indicator instead. A second, narrower gap in the same area:
`ScrollView::on_scroll` delivers the release-settle one event late, so the indicator cannot ride the
baseline's own settle motion and instead runs independent `snap`/`retract` animation controllers
seeded from the pull distance observed at release/cancel.

**Applies to**: any app using `frust_material::refresh_indicator` — the pulled content underneath
does not visually "hold" at the indicator's offset the way the M3 reference does, and the indicator
never inherits the scroll view's own settle easing.

**Why accepted**: per the design-system charter, `plugins/material` may not patch `frust-widgets` to
add the missing seam (`docs/PLUGINS_ARCHITECTURE.md`'s Design-System Plugins charter). A real fix is
a `frust-widgets`/`ScrollView` addition — a hold-until-released offset seam, and/or a same-frame
settle-delivery fix — not something this crate can attempt.

**Evidence**: `plugins/material/src/refresh_indicator.rs` module doc's "Documented seam gap: the
scroll offset is not held during a refresh" section (incl. the `on_scroll` one-event-late note).

### `material-rail-modal-no-back-dismiss` — a modal `NavigationRail`'s expanded state dismisses on scrim tap only, no Escape or Android back

**Observed**: with `NavigationRailModality::Modal`, the expanded rail overlays content behind a
scrim and reports `NavigationRailView::on_dismiss_modal` on a scrim press — the only dismissal
wired. Neither Escape nor an Android back press closes it, matching the reference exactly: upstream
wires only `GestureDetector(onTap: widget.onDismissModal)` around its scrim, with no `Focus` and no
key handling, despite `M3ENavigationRailModality.modal`'s own doc comment falsely claiming it
"dismisses on tap/esc". This port matches upstream's code, not its comment.

**Applies to**: any `frust_material` app using `navigation_rail` with `NavigationRailModality::Modal`
— an expanded modal rail has no key-driven dismiss path; an app that wants Escape/back handling must
wire it at the mount itself (a `frust::BackHandler` or its own key handling) and flip the dismiss
prop from there.

**Why accepted / fix direction**: the modal rail's scrim is deliberately painted in-widget rather
than routed through `crate::overlay::modal`, the catalog's modal host — that host is route-like (a
transparent navigator page with its own `BackPolicy`-staged exit ramp turning Escape/Android back
into a dismiss), while the reference's modal rail is an ordinary in-tree widget whose lifetime is
entirely a function of the `modality`/`type` props the app already owns; routing it through the
modal host would hand the navigator authority over a lifetime the app is already controlling. Upstream
parity plus that app-owned-modality design is why the gap is accepted as-is rather than patched to
match its own doc comment. A real fix is either routing the modal rail through the modal host (and
accepting the lifetime-authority conflict that motivated staying in-widget) or adding a standalone
key-dismiss arm (a `BackHandler`-shaped Escape/back listener) alongside the existing scrim tap.

**Evidence**: `plugins/material/src/navigation_rail.rs` module doc's "Modal presentation: painted
in-widget, not through the modal host" section (incl. the upstream doc-comment-vs-code note).

### `material-dynamic-color-injection-only` — Material You dynamic color is unreachable; only a seed-color injection path exists

**Observed**: Material You's per-device wallpaper-derived dynamic color is an OS platform-channel
capability, unreachable from `frust_material` under the design-system plugin charter (frust +
kurbo/peniko only, no OS reach — `docs/PLUGINS_ARCHITECTURE.md`'s Design-System Plugins charter).
The only injection path that exists is
`theme_from_seed(seed: Color, brightness: Brightness) -> Theme` (`plugins/material/src/tokens/
hct.rs:966`): an app that obtains an OS accent color some other way (no such OS-facing plugin
exists yet) can feed it in as a seed and push the regenerated `Theme` through the framework's own
`set_default_theme`/`set_app_theme` seams — there is no seam that accepts a caller-built
`ColorScheme` directly, only a single seed color.

**Applies to**: any `frust_material` app wanting true Material You theming.
`examples/material3-demo`'s theme settings screen reflects the gap directly: its "Dynamic color"
row is shown, disabled, with a "Not available — frust has no device wallpaper palette to read"
supporting line, rather than wired live or dropped from the list.

**Why accepted / fix direction**: the plugin charter bars OS reach outright, so this crate cannot
close the gap itself; a real fix needs a separate OS-facing plugin (a wallpaper-palette or
platform-theme capability) to source the color, which `theme_from_seed` could then consume as its
seed.

**Evidence**: `plugins/material/src/tokens/hct.rs:966` (`theme_from_seed`); `examples/material3-demo/src/pages/
theme_config_page.rs`'s `toggles` (the disabled "Dynamic color" row and its supporting text);
`examples/material3-demo/src/theme/settings.rs` module doc ("Dynamic (device-sourced) coloring is
not modelled at all").

### `material-no-focus-traversal` — no material control except its text fields is a Tab stop, so focus does not return to a material opener

**Observed**: the catalog ports per-widget focus **visuals** throughout (state-layer focus rings
and outlines, gated on `PaintCtx::has_focus`). The framework has root Tab/Shift+Tab traversal over
`Widget::is_focusable` stops ([CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s Keyboard Shortcuts and
Traversal), but no `frust_material` control answers `is_focusable` except through the baseline
`TextInput` it wraps (the `text_field` and the search view's field are Tab stops), so Tab never stops
on a button, split button, slider or any other material control and such a control's focus arrives
only through its own claim from a `Down`.
`button/mod.rs` and `split_button.rs` record the gap as an "Honest limitation" (wording that
predates the root walk; the catalog's missing opt-ins are what keep it true); `slider/mod.rs`'s
thumb ring is ported and painted, but nothing focuses a slider for the same reason. The overlay
hosts do take focus as they open, so Escape and the panel keys need no press first, but a host
returns focus on close only to an opener that is a Tab stop: after a dialog, a sheet or the FAB
menu opened from a material button closes, focus lands nowhere (seen at a macOS gate with
synthetic input).

**Applies to**: every interactive `frust_material` component except the text fields, and every
material overlay opened from one. Module docs call the traversal gap out explicitly for buttons, split button and sliders.

**Why accepted / fix direction**: per-control catalog work — each control answers `is_focusable`,
activates on a bare Space/Enter while focused, and reads its ring through
`PaintCtx::is_focused_for_ring` for keyboard-only display. The ported focus **geometry** is what
those opt-ins will light up, and the focus return follows from them.

**Evidence**: `plugins/material/src/button/mod.rs` module doc's "Focus ring" section ("Honest
limitation"); `plugins/material/src/split_button.rs` module doc ("Honest limitation, the same one
[`mod@crate::button`] records"); `plugins/material/src/slider/mod.rs` module doc's "Focus outline:
geometry ported, reachability limited" section; a macOS 27.2.1 gate driven by synthetic CGEvent keys
and mouse, where focus returned after shadcn and Glyph overlays closed but not after the material
dialog, sheet or FAB menu (Windows and Linux not checked).

### `material-descoped-flutter-isms` — two Flutter-framework mechanisms the port doesn't attempt

**Observed**: two Flutter-framework-level mechanisms the M3E reference leans on have no
counterpart in this workspace; each affected component's own module doc records the descope in
place rather than silently dropping the behavior.

- **Form-field validation + state restoration** (`dropdown`): the reference wraps
  its tree in a Flutter `FormField` for `validator`/`autovalidateMode`, rendering an error line and
  recoloring the border through `formState.hasError`; this workspace has no `Form`/`FormField`
  equivalent to register with, and Flutter's state-restoration plumbing has no counterpart at all.
  An app that needs validation renders its own message and drives `DropdownFieldView::error` itself.
- **Native platform menu style** (`split_button`): upstream's third menu style
  (`M3ESplitButtonMenuStyle.native`, Flutter's own `showMenu` platform route) is descoped — this
  framework hosts no platform menu to route to. Only the popup and bottom-sheet styles ship.

**Applies to**: `frust_material::dropdown` (no validator/autovalidateMode, no
restored field state); `split_button` (no native platform menu style — an app on a platform whose
OS ships one sees the popup or bottom-sheet style instead).

**Why accepted**: a deliberate v1 scope line recorded in each component's own source, not a bug —
closing either needs framework-level work (a `Form`/`FormField` primitive plus restoration
plumbing, or a platform-menu host), neither of which has a caller beyond this port yet to justify
building ahead of need.

**Evidence**: `plugins/material/src/dropdown/mod.rs` module doc's "Descoped: form-field validation
and restoration" section; `plugins/material/src/split_button.rs`'s header comment ("upstream's
third menu style … is descoped").
