# Charts and QR

The platform-free live chart family and the canvas-painted QR code view.

Owning crates: `frust-charts`, `frust-qr`

Read when: changing a chart, a series handle, the repaint-on-write contract or `qr_code`.

## Overview

`plugins/qr` (`frust-qr`) is likewise facade-tier: a canvas-painted, scannable `qr_code(payload)`
view.

`plugins/charts` (`frust-charts`) is platform-free and facade-tier too: live charts over shared
`Series` (a fixed-capacity ring, `None` a gap), `TimedSeries` (timestamped points bounded by count
and/or time window; `SeriesSource` lets `time_series` and `sparkline` take either), `Samples`,
`Categories`, `Points` and `Candles` handles that a background thread writes, each write calling
`frust::request_repaint` once so charts repaint with no rebuild and no frame loop; the one exception
is a paint-time layout request when an automatic `YAxis` changes its tick set or a `Categories`
label changes. Components: `time_series`, `sparkline`, `meter`/`meter_segments`/`meter_strip`,
`heat_cells`, and six families (`bar_chart`, `pie_chart`, `gauge`, `scatter_chart`, `radar_chart`,
`candlestick_chart`); `YDomain` (incl. `auto()`)/`nice_max` pick the y range and `Tone` is the
threshold colour scale. Charts are display-only and tap-transparent by default (the
`pie_chart`/`gauge` centre child aside); `time_series` opts in to a scrub (`on_scrub`) that makes
its plot handle presses. Colours come from the caller, then the theme, then `Tone` fallback
constants.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/charts` | Facade-tier live charts (`time_series`, `sparkline`, `meter`/`meter_segments`/`meter_strip`, `heat_cells`, `bar_chart`, `pie_chart`, `gauge`, `scatter_chart`, `radar_chart`, `candlestick_chart`) over shared `Series`/`TimedSeries`/`Samples`/`Categories`/`Points`/`Candles` handles that repaint on write; opt-in `YAxis` and `on_scrub`; `YDomain`/`nice_max` y scale and `Tone` colours; display-only unless scrubbing |
| `plugins/qr` | Facade-tier QR code view (`qr_code(payload)`, ECC level, quiet zone, colours) over `qrcode`, painted on a canvas; also `encode`/`QrMatrix` for the raw module matrix |

## Layer Dependencies

`qr` and `charts` name no framework crate but the `frust` facade (default features off).
