# Child Lists and Erasure Rules

Keyed and sequence child lists, and the erase-once rule with its `// erasure: keep` marker forms.

Owning crates: `frust-widgets`, design-system plugins

Read when: writing a container or catalog list parameter, adding `any()`, or placing an `erasure:
keep` marker.

## Child Lists

- **Keys must be unique within a list; keyed and unkeyed children may share it.** `keyed(key, view)`
  builds a keyed `Flex` child; `column()`, `row()`, `grid()` and `wrap()` take `.keyed(..)`. A keyed
  child is matched by key, an unkeyed one by its order among the unkeyed children of its list,
  whatever keyed children sit between them. Inserting or removing an unkeyed child therefore shifts
  the later unkeyed ones onto each other's widgets, so key a child whose state must not move. For a
  held press and focus, a mixed list's unkeyed children follow the next bullet's rule, counted
  among themselves; a keyed child that does not swap keeps its own. A repeated key is caught by a
  `debug_assert!` and falls back to positional matching in release (never panics live). A matched
  reorder relocates the existing widget rather than rebuilding it. When the matched children of a
  mixed list only change order, the reconciler reports `LAYOUT | PAINT`; for the same change in an
  all-keyed list it reports only what the children report.

- **Unkeyed children, alone or in a mixed list, lose a held press or focus only where identity may
  have moved.** An `Either`/`EitherOfN` arm swap in a list that kept its length clears just that
  slot, so a press held on a later sibling survives. An `AnyView` slot whose concrete widget type
  changed clears every surviving child from that slot on, since it may be a removal that moved the
  later children up. A swap of either kind together with a length change clears from the first swap
  on. A pure length change clears nothing. Positional matching cannot tell a same-typed prepend from
  a content change, so use `keyed(..)` when a child's identity must follow its content.

- **Children are a sequence; write tuples for mixed types.** `Column`/`Row`/`Stack`, the builders'
  `.children(..)` and every catalog list parameter take `impl ViewSeq<State, M>` (declare the marker
  generic `M` on the API; callers never name it). Pass a tuple of up to 12 views when the children
  differ in type (`Column((app_bar(), body, footer))`), nest a tuple beyond 12, and keep `Vec<V>`
  for homogeneous or dynamic lists. A tuple reconciles by position; `keyed(..)` identity needs a
  `Vec`. An optional child is `.when(cond, || v)` / `.when_some(opt, |x| v)` — or an `Option`
  element in a tuple, which drops its slot the same way. An iterator goes through `views(iter)`; a
  bare `.collect()` passed to a sequence API needs `.collect::<Vec<_>>()`, and a turbofish caller of
  such an API writes `::<State, _>`.
- **A catalog list helper erases once, inside.** `fn items<M>(seq: impl ViewSeq<S, M>)` calls
  `seq.extend_views(&mut self.children)`; never ask callers for `Vec<AnyView>` or wrap elements in
  `any()` at the call site. A list that must stay erased (a `Vec<AnyView>` field) is marked `//
  erasure: keep <why>` for the tripwire.

- **A transparent single-child wrapper forwards the first-line baseline.** Implement
  `Widget::baseline` as `self.child.baseline_in_parent()` so an aligning row sees the text through
  the wrapper; without it the child top-aligns. Forwarders include Padding, Align, SizedBox,
  ConstrainedBox, Container, Semantics, GestureDetector, KeepFocus, Clip, RepaintBoundary, SafeArea,
  the animated opacity and scale wrappers, GlassSurface, WindowDragRegion, Hero, DragTarget, the
  platform-view shield, MouseRegion, AutoScrollZone, PinchDetector, Shortcuts and Either/EitherOfN;
  Button, Radio and Checkbox forward their label's (an empty-label Checkbox or Radio reports none).
  Deliberately not forwarding: the pan-zoom view (it transforms its child), the item strip and strip
  sliver (several children), the switchers, presence, the overlay portal, the platform view and the
  semantics label. `crates/frust-widgets/tests/baseline_forwarding.rs` pins both lists
  (`NON_FORWARDERS` names each reason).

## Erase at the API Boundary

Extends the shared rule in [CODE_STANDARDS.md](../CODE_STANDARDS.md): erasure happens once, inside
the API. Reach for these idioms before `any()`: fluent builders (`column().child(..)`), tuples for
mixed child types, `views(iter)` for iterators, `either(cond, || a, || b)` for two arms, `EitherOfN`
(3-8) for a `match`, and `impl View` / `impl ViewSeq` helper parameters. Use `Either` (or
`either(..)`) only when the two arms have different concrete view types. When both arms produce the
same concrete type, compute the differing props or children in an `if` and construct that one type
once: `Either` reconciles a Left/Right swap as a teardown and remount, so the subtree loses
in-flight gestures and can orphan focus, where the same type reconciles in place (an app migration
hit this in button, gesture detector and safe-area wrappers). The four APIs once taking pre-erased
views now erase internally: `frust-material`'s `button_group` icon family, `split_button`'s
`leading_icon`, `frust-beui`'s `extra_rows`, and `clean-signals-frust`'s `async_view`.

A site that must stay erased carries `// erasure: keep <why>` in one of six places: on the call's
own line, alone on the line above it, on the first line of an enclosing `vec![..]`, `let` statement
or `match`, on the enclosing fn signature (the `fn` line, its `->` line, or alone above the `fn`),
on an accumulator `let`, or inside the call. The accumulator form is a marker on, or alone above, a
`let [mut] v` whose type or initializer names `AnyView`, or an untyped one whose `vec![..]` holds a
direct `any(..)` element (the whole element, not wrapped) or that starts as exactly `Vec::new()`,
`Vec::with_capacity(..)` or `vec![]` and is later pushed or inserted a direct `any(..)` (so no `:
Vec<AnyView<_>>` annotation is needed): it covers every erasure call that is an argument of
`v.push(..)`, `v.insert(..)` or `v.extend(..)` in the same fn (not other vecs, not a shadowing
re-binding). The in-call form is an own-line marker strictly inside an erasure call's parentheses,
or directly before the argument holding it in the statement-level call; this is what rustfmt
produces for a multi-line `any(..)`. It covers that call for rule U and the T1-T7 keep exemption; a
marker inside a nested closure or block does not escape, and a bare marker does not count. rustfmt
moves a `{ // erasure: keep ..` trailer onto the first body line; that form is accepted as
fn-scoped. The rustfmt-stable placements are the end of the `->` line with `{` on the next line, the
end of the `any(..)` line, the accumulator `let` line (or alone above it), and the in-call own-line
form. The marker must carry a reason: a bare `// erasure: keep` does not satisfy rule U (the checker
enforces this). A fn-signature marker covers every call in that fn, so its reason must cover them
all. Do not add a marker merely to silence the tripwire; [TESTING.md](../TESTING.md) describes what
`scripts/ci/erasure-check.sh` enforces.

Codemod rule T7 skips some helpers (listed per bucket in its output). A helper whose same-file call
is taken by `&` (e.g. `build_child(&self.x_view())`), or is bound by an untyped `let x = name(..);`
and later borrowed as a bare `&x` or `&mut x` in the same block, is excluded as "taken by
reference". A helper with a lifetime parameter or an elided reference parameter is rewritten to
`impl View<S> + use<..>` listing type parameters only, in any edition, because `View` is `'static`
and a captured borrow would make the opaque type non-`'static`; an argument-position `impl Trait`
skips with a note. A local fn shadows a builder only in its own module and descendants. Non-private
helpers (`T7-visible`) are not rewritten without `--t7-visible`, because callers in other modules
may rely on `AnyView`; a caller picking such a helper two-arm in another module needs `either`
there, so the migration crosses module boundaries.
