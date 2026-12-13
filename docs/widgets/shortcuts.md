# Shortcut Binding Conventions

How app code binds chords, menu items and holds, and how widgets treat key-up and activation.

Owning crates: `frust-widgets`, `frust-core`

Read when: binding a chord with `shortcuts(child)`, answering a menu item, adding a hold binding, or
handling `KeyUp`.

## Keyboard Focus and Shortcuts

The routing (declined-key chain, traversal, focus ring) is CORE's — see
[CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s Keyboard Shortcuts and Traversal; the shared
activation and focus-look rules are in [CODE_STANDARDS.md](../CODE_STANDARDS.md)'s Interaction
Semantics. On Android and iOS every hardware key reaches the tree before the platform text system,
so a chord a focused field declines for its own reasons matches a binding first, while a press the
field leaves to the platform reaches no binding (see
[hardware-keyboard.md](../shells/hardware-keyboard.md)). A custom editable leaves a press with
`EventCtx::leave_key_to_platform` before returning `Ignored`.

- **App code binds chords with `shortcuts(child)`.** `.on(spec, label, handler)` binds in the
  `Local` tier, `.global(..)` in `AppGlobal`, and `.bind(Chord, label, scope, handler)` takes a
  built `Chord`; the result, `ShortcutsView`, holds its child inline, so it is transparent to
  layout, hit testing, traversal and slivers. Bindings declare before the child paints, so a nested
  wrapper's binding for the same chord wins; an id stays with its chord and scope at its
  position, a held hold's moves with it.
  `.on`/`.global` panic on a spec that does not parse — use `.bind` for a spec read at runtime. A
  palette lists `frust::shortcut_hints()` from `Component::build` (`BuildCtx::shortcut_hints()` in a
  hand-written view): the previous frame's declarations, then the enabled menu chords, labelled with
  `Chord::display`. A press binding fires on the press and on every auto-repeat of it; a repeat of a
  key the root no longer holds (a focus-loss cancel released it) reaches no binding.

- **A chord binding can be filed under a group.** `.group("Panes")` names the group of every chord
  binding added after it on that builder, until the next `.group(..)`; bindings added before any
  `.group(..)` have none, and menu items are never grouped. The name reaches hint lists as
  `ShortcutHint::group` and the mobile shortcut overlays as a title prefix (see
  [hardware-keyboard.md](../shells/hardware-keyboard.md)); changing only a group changes the hint
  set. Order matters: `shortcuts(x).on("Mod+A", ..).group("Panes").on("Mod+B", ..)` groups `Mod+B`
  alone.

- **A menu item is answered with `.on_menu(item_id, handler)`, not a second chord binding.** The id
  is the `MenuItemSpec` id; the handler runs once per activation, whether the item was clicked or
  its chord pressed (natively or on the key path), and a nested wrapper binding the same id wins.
  Binding the item's chord with `.on` as well answers the key at the shortcut tier, so the item
  never fires and `menu_events()` never reports it. While a modal is open only a handler inside it
  runs.

- **A hold is a hold binding, not a press handler plus `KeyUp`.** `.on_hold(spec, label, |state,
  held|)` (`.global_hold`, `.bind_hold` likewise) reports `true` once when the chord goes down and
  `false` exactly once on the key's release (a modifier let go first does not matter) or a held-key
  cancel (window focus loss); an auto-repeat is answered, so it falls to no lower tier, but never
  re-fires. The chord needs a non-modifier key. Holds are matched by chord and scope across a
  rebuild, so inserting, removing or reordering other bindings keeps a held hold held. It also
  reports `false` once, after the diff, on unmount or when no hold binding with that chord and
  scope remains (dropped, or turned into a press binding). A hold is identified by chord and
  scope only: a surviving hold on them takes over a dropped held one and gets the `false`.

- **A widget that answers `KeyUp` treats it as idempotent "no longer down", never as activation.**
  It reaches whatever holds focus at delivery, so it may name a key this widget never saw pressed,
  and the root also synthesizes one (no modifiers) on a held-key cancel or a re-press. `TextInput`
  ignores it.

- **`KeyEvent::is_activation` is the one activation predicate** (a bare, non-repeat Space or Enter).
  `frust-widgets` gates it on focus in its crate-private `activation(ctx, event)` helper and every
  shadcn control calls it; beUI's `press::is_activation_key` and material's split button still carry
  their own copies, which also accept a repeat or a modified press — a known gap, not a model.
