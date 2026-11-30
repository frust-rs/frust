# Frust - WIDGETS Code Standards

Widget child-list, theming and animation conventions for the WIDGETS unit (`frust-widgets`,
`frust-theme`) — the rules a baseline-widget, catalog, or third-party design-system author writes
against. Everything shared with the rest of the workspace — language idioms, error handling, naming,
anti-patterns, interaction semantics, semantics, testing, comment conventions, and the
widget-authoring rules (erasure at the API boundary, the `frust::authoring` seam) — lives in
[CODE_STANDARDS.md](CODE_STANDARDS.md) and binds here too.

Detail lives in topic files under `docs/widgets/`; each opens with its purpose, owning crates and a
"Read when" line.

## Child Lists

Keyed child lists, tuple children, and how a catalog list helper erases once.

- [child-lists-and-erasure.md](widgets/child-lists-and-erasure.md) — Read when writing a container or catalog list parameter.

## Erase at the API Boundary

Extends the shared rule in [CODE_STANDARDS.md](CODE_STANDARDS.md): erasure happens once, inside the API.

- The idioms, the `// erasure: keep` marker forms and codemod rule T7 are in [child-lists-and-erasure.md](widgets/child-lists-and-erasure.md) (section of the same name).

## App Code Style

- [app-code-style.md](widgets/app-code-style.md) — Read when writing a template, README, rustdoc, website or playground snippet.

## Theming & Animation Conventions

- [theme-token-resolution.md](widgets/theme-token-resolution.md) — precedence, fallbacks, themed text families, tokens over hardcoding. Read when a widget reads theme tokens.
- [animation-and-time.md](widgets/animation-and-time.md) — the two clocks, animation controllers, reduce-motion, cosmetic loops. Read when adding an animation.
- [design-system-authoring.md](widgets/design-system-authoring.md) — the authoring seam, `visit_children!`, installation, state layers, glass. Read when writing a catalog or container.

## Keyboard Focus and Shortcuts

Routing is CORE's ([CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)); shared activation and focus-look rules are in [CODE_STANDARDS.md](CODE_STANDARDS.md).

- [shortcuts.md](widgets/shortcuts.md) — chord, menu and hold bindings, `KeyUp`, activation. Read when binding a key.
- [focus.md](widgets/focus.md) — Tab stops, focus narrowing, `AppearFocus`, focus ring, focus-link routing. Read when changing focus behaviour.

## See Also

- [CODE_STANDARDS.md](CODE_STANDARDS.md) — the shared conventions every widget also follows,
  including Interaction Semantics (`Widget::event`) and Semantics Conventions
- [WIDGETS_ARCHITECTURE.md](WIDGETS_ARCHITECTURE.md) — the unit's design
