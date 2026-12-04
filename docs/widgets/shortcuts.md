# Shortcut Binding Conventions

How app code binds chords, menu items and holds, and how widgets treat key-up and activation.

Owning crates: `frust-widgets`, `frust-core`

Read when: binding a chord with `shortcuts(child)`, answering a menu item, adding a hold binding, or
handling `KeyUp`.

## Keyboard Focus and Shortcuts

The routing (declined-key chain, traversal, focus ring) is CORE's — see
[CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s Keyboard Shortcuts and Traversal; the shared
activation and focus-look rules are in [CODE_STANDARDS.md](../CODE_STANDARDS.md)'s Interaction
Semantics.

- **App code binds chords with `shortcuts(child)`.** `.on(spec, label, handler)` binds in the
  `Local` tier, `.global(..)` in `AppGlobal`, and `.bind(Chord, label, scope, handler)` takes a
  built `Chord`; the result, `ShortcutsView`, holds its child inline, so it is transparent to
  layout, hit testing, traversal and slivers. Bindings declare before the child paints, so a nested
  wrapper's binding for the same chord wins; ids are allocated at build and kept by position.
  `.on`/`.global` panic on a spec that does not parse — use `.bind` for a spec read at runtime. A
  palette lists `frust::shortcut_hints()` from `Component::build` (`BuildCtx::shortcut_hints()` in a
  hand-written view): the previous frame's declarations, then the enabled menu chords, labelled with
  `Chord::display`. A press binding fires on the press and on every auto-repeat of it; a repeat of a
  key the root no longer holds (a focus-loss cancel released it) reaches no binding.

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
  re-fires. The chord needs a non-modifier key. A held binding also reports `false` once, after
  the diff, when its wrapper unmounts, when it is dropped from the list, or when its slot becomes a
  press binding or another chord or scope. A rebuild keeps the held flag only where the binding at
  that position is the same hold (chord and scope). Bindings are matched by position, so removing
  or reordering an earlier binding also ends the hold of a later held binding: it reports `false`
  once although it is still declared and the keys are still down, and a key auto-repeat reports
  `true` again. Keep hold bindings at stable positions.

- **A widget that answers `KeyUp` treats it as idempotent "no longer down", never as activation.**
  It reaches whatever holds focus at delivery, so it may name a key this widget never saw pressed,
  and the root also synthesizes one (no modifiers) on a held-key cancel or a re-press. `TextInput`
  ignores it.

- **`KeyEvent::is_activation` is the one activation predicate** (a bare, non-repeat Space or Enter).
  `frust-widgets` gates it on focus in its crate-private `activation(ctx, event)` helper and every
  shadcn control calls it; beUI's `press::is_activation_key` and material's split button still carry
  their own copies, which also accept a repeat or a modified press — a known gap, not a model.
