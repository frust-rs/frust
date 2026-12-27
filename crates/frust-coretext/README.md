# frust-coretext

Glyph outlines from CoreText for Apple fonts whose outlines the Rust font stack cannot read. Some system fonts, PingFang (the Chinese system font) among them, keep their outlines only in an `hvgl` table, so text in them would come out blank.

This is an internal building block of Frust, used by `frust-engine` (GPU rendering) and `frust-text-raster` (CPU rendering). Apps do not need to depend on it directly.

The font is opened in CoreText by its PostScript name. Before any glyph is drawn the crate checks that:

- CoreText returned exactly that name, not a substitute;
- the font's bytes and CoreText's face agree on glyph count, units per em, variation axes and a sample of the character map;
- a variation instance (a chosen weight, for example) is not contradicted when read back from CoreText.

A face or instance that fails is refused, and the caller decides how to report it. The crate keeps no cache and writes no logs.

Outside Apple targets the crate builds and does nothing: opening a face returns `Refusal::Unsupported`.
