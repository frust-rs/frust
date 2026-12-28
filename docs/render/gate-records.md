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
of `rasterize`, which also lays out and un-premultiplies. The heap peaks are not those of the crate
either; its own are below.

## Linux

Linux desktop, 2026-12-25 (Intel i5-12600, x86_64, Manjaro), release build, median of 31 with the
fastest and the slowest run, on a machine that was also doing other work. Each run is a whole
`rasterize` on one `TextContext`; the slowest is mostly the first, which loads the fonts. The demo
is the playground's line, wrapped at 300 units.

| Drawn | Image | Detected level (AVX2) | Scalar level | Heap peak |
|-------|-------|----------------------:|-------------:|----------:|
| Demo, 48 px | 608 x 199 | 0.67 ms (0.63 to 46.95) | 0.86 ms (0.81 to 0.96) | 0.61 MiB |
| Demo, 96 px | 1208 x 390 | 1.45 ms (1.39 to 2.29) | 1.88 ms (1.79 to 2.07) | 2.06 MiB |
| Demo, 160 px | 2008 x 644 | 2.89 ms (2.68 to 5.25) | 3.61 ms (3.22 to 3.97) | 5.34 MiB |
| One line, 160 px | 8807 x 218 | 4.61 ms (4.32 to 23.39) | 6.22 ms (5.75 to 6.60) | 8.02 MiB |

- The peak is 1.08 to 1.33 times the image's bytes. While the image was still cropped from a larger
  canvas it was 2.7 to 3.6 times, in the same four cases.
- The scalar level costs 1.25 to 1.35 times the detected one. It is not used: it cannot be chosen on
  arm64 ([text-rasterize.md](text-rasterize.md)).
- Computing the ink of the demo took 26 us (24 to 72).
- **Not run:** the same on a phone, and a comparison of sizes between x86_64 and arm64 machines. The
  unit test `every_machine_computes_the_same_sizes_and_positions` makes that comparison on any
  machine it runs on.

## Apple

Run on 2026-12-25 and 26, on an arm64 Mac with macOS 27.2.1 and an iPhone 13 mini with iOS 27.3.

- **Build and tests:** the workspace tests, the facade with `text-raster`, and this crate's tests
  passed on arm64 macOS and in the iOS Simulator. The goldens matched the baselines made on x86_64,
  and the per-case size and position table matched on both.
- **iPhone, the playground demo at 48, 96 and 160 px:** images of 608 x 133, 1208 x 258 and
  2008 x 424 px with baselines 48.0, 92.0 and 150.7, each with 0 skipped glyphs and not clipped.
  Latin, Vietnamese, Cyrillic, Han, Thai and Arabic were all visible, and no mark, descender or
  line end looked cut, judged on images the page scales to one on-screen size. A draw took 25 to
  68 ms after a first press of 99.5 ms; five at 160 px took 32.8, 33.7, 57.8, 37.6 and 33.0 ms.
  The app linked `vello_cpu` and `glifo` without linker warnings and logged no panic.
- **macOS, system fonts at 48 px:** Latin, kana and Korean were drawn. Chinese, and the kanji of a
  Japanese string, came out empty and were counted as skipped (2 for a two-character string); an
  emoji was skipped and counted.
- **Not run on Apple platforms:** Japanese, Korean, Traditional Chinese and emoji on the iPhone; a
  draw proven to run while the app was in the background; an iOS 26.x device; which face drew the
  Han characters on the iPhone was not identified. The iPhone run used the commit before the last
  two changes, which left sizes and positions unchanged.

## Chinese in the Apple system font

Run on 2026-12-28, on an arm64 Mac with macOS 27.2.1 and an iPhone 13 mini with iOS 27.3. Each
device drew `样片` and `陈雅` (zh-Hans) and `樣片` (zh-Hant) at weights 400 and 700 with a probe
added to the playground for the run, not checked in.

- **Faces:** the system chose `PingFangSC-Regular` and `PingFangSC-Semibold` for zh-Hans and
  `PingFangTC-Regular` and `PingFangTC-Semibold` for zh-Hant on both devices. Each face had outlines
  only in `hvgl`.
- **Mac, release build:** images of 69 x 49 px at 32 px and 406 x 284 px at 200 px, 0 skipped
  glyphs, not clipped, bounds exact. Weight 700 inked more pixels than 400. The glyphs were read by
  eye and were the right characters, upright. The first call in the process took 7.2 ms and later
  calls 0.15 to 0.4 ms.
- **iPhone, debug build:** all six cases gave a 65 x 45 px image with 0 skipped glyphs, not clipped,
  bounds exact, and ink (704 to 1311 pixels; more at 700 than at 400 in every pair). The first call
  took 8.7 ms and later calls 0.7 to 2.8 ms. The playground's own demo still reported 0 skipped
  glyphs at 48 and 160 px.
- **Not run:** the probe's images were not looked at on the iPhone; no side-by-side with the same
  text on screen on either device; Japanese kanji; an iOS 26.x device; a hosted macOS runner. Both
  runs used the commit before the 1024-outline limit, which these two-glyph strings do not reach.
