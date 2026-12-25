# Gate Records

Dated device results and measured costs for drawing text into an image on the CPU
([text-rasterize.md](text-rasterize.md)).

Owning crates: `frust-text-raster` and `examples/playground`

Read when: checking what has run on which device, or what is still owed.

## Android

Android, 2026-12-25, OnePlus 9 (Android 15, API 35), playground debug build, Images page,
*Rasterise* group. The line drawn is Latin, Vietnamese, Cyrillic, Han, Thai and Arabic at 24 px,
scale 2, wrapped at 300 units.

- **Passed:** every script drew through the system's fallback fonts with no missing-glyph box, the
  Vietnamese and Thai marks in place and the Arabic joined. The status line read 608 x 134 px,
  baseline 48.0, 0 skipped glyphs.
- **Passed:** five presses took 85.0 ms (the first), then 36.7, 25.6, 27.2 and 21.9 ms. Each press
  builds a new `TextContext`; the time covers `rasterize` alone.
- **Passed:** no crash, ANR or StrictMode line in the log, and the process kept its id.
- **Not run:** in the build tested, the one before the size control was added, a 160 px
  export-size line was not run (that build had no size control; a separate experiment drew 160 px
  lines on this phone, see Experiment costs). Drawing while the app is in the background: the app
  was sent Home in the same instant as a press and showed a fresh result on return, but a draw this
  short cannot be shown to have run after the app left the foreground. Japanese kana are not in the
  demo line.

### Experiment costs

What it cost in an experiment, one 160 px line at three widths:

| Image width | Raster time | Heap peak |
|-------------|------------:|----------:|
| 2,000 px | 0.5 ms | 3.3 MiB |
| 9,000 px | 2.9 ms | 15 MiB |
| 20,000 px | 7.2 ms | 33 MiB |

OnePlus 9 (Snapdragon 888, Android 15), release build, median of 15, measured 2026-12-25. The times
are the raster step alone, from an experiment that came before the crate: they are not a benchmark
of `rasterize`, which also lays out and un-premultiplies.

## Apple

The macOS and iOS results are added by the Mac gate.

Reported, 2026-12-25: Chinese came out empty on macOS 27.2.1 and was drawn on an iPhone 13 mini with
iOS 27.3.
