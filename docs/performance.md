# Performance

## Budgets

| | Target | Limit |
| --- | --- | --- |
| Private working set of the engine | 50 MB | 100 MB |
| Processor at rest | Nothing measurable | |
| Frames | At most one per refresh of the display | |
| Added input latency | None by design, input is never touched | |

## Results

Version 0.1.0, 28 December 2026. Intel Core i9-14900K, drawing on its integrated UHD Graphics 770, Windows 11, 3360 x 1440 and 1760 x 1440 at 150 Hz and 100% scaling, default settings.

### Engine

`cargo run --release -p glint --example drive -- 5`

| Phase | One core | Million cycles per second | Private working set | Committed |
| --- | --- | --- | --- | --- |
| Resting pointer | 0.00% | 0.4 | 19.3 MB | 33.9 MB |
| Moving, 800 px/s | 3.75% | 123 | 20.4 MB | 34.9 MB |
| Moving, 3000 px/s | 3.44% | 111 | 24.6 MB | 39.0 MB |
| Moving, 8000 px/s | 6.25% | 164 | 26.0 MB | 40.8 MB |

One core of this processor is about 3% of its total capacity. The guard process adds 1.2 MB and uses no processor time. The settings window needs 43 MB while it is open.

The pointer moves with 1000 reports per second. Resting phases only count seconds without any input. Processor time has a resolution of 15.6 ms, so the cycles are the more precise value.

### One frame

`cargo run --release -p glint-render --example bench`

| Scenario | CPU average | GPU average | Copies |
| --- | --- | --- | --- |
| 1500 px/s | 74 us | 72 us | 210 |
| 6000 px/s | 132 us | 148 us | 424 |
| 8000 px/s, 200% scaling | 509 us | 633 us | 849 |
| All settings at maximum, 200% scaling | 1388 us | 1749 us | 1884 |

A refresh at 144 Hz lasts 6944 us.

### Flicker while typing

`cargo run --release -p glint --example typing`

Text fields hide the pointer during typing. With and without Glint its visibility changes once over 32 key presses. An early version that toggled the overlay window caused 50 changes, which is why the window now stays in place.

## Not measured

- The latency between a movement and the visible blur. That needs a high-speed camera. The native pointer is unaffected because the compositor draws it independently of Glint.
- Other GPUs, scaling above 100% on the desktop, Windows 10 and battery use.
