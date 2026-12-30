# Performance

## Budgets

| | Target | Limit |
| --- | --- | --- |
| Private working set of the engine | 50 MB | 100 MB |
| Processor at rest | Nothing measurable | |
| Frames | At most one per refresh of the display | |
| Added input latency | None by design, input is never touched | |

## Results

The first two tables show the first version, 28 December 2026. What changed since then follows in "Lighter engine". Intel Core i9-14900K, drawing on its integrated UHD Graphics 770, Windows 11, 3360 x 1440 and 1760 x 1440 at 150 Hz and 100% scaling, default settings.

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

### Lighter engine

29 December 2026. The frame on the same computer, `bench` as above:

| Scenario | GPU before | GPU after | Copies before | Copies after |
| --- | --- | --- | --- | --- |
| 1500 px/s | 72 us | 42 us | 210 | 96 |
| 6000 px/s | 150 us | 86 us | 424 | 194 |
| 8000 px/s, 200% scaling | 633 us | 283 us | 849 | 288 |
| All settings at maximum, 200% scaling | 1749 us | 1578 us | 1884 | 1624 |

The engine on a GitHub runner with `drive`. It has no GPU, so drawing is part of the processor time and the numbers only compare with each other:

| Phase | Million cycles per second before | After |
| --- | --- | --- |
| Moving, 800 px/s | 880 | 435 |
| Moving, 3000 px/s | 1281 | 1086 |
| Moving, 8000 px/s | 2044 | 2034 |

- **Mouse reports**: a report cost about 50,000 cycles, even though nothing used it. They now stop while frames are drawn.
- **Copies**: half as many show the same picture. Against one with many times the copies no pixel differs by more than 5 of 255 steps, before it was 4.
- **Slow movement**: below 60 px/s the blur is invisible, and nothing is drawn any more.
- **Rest**: no timers are left. The test `rest` fails when any thread of the engine uses a single cycle in three quiet seconds.

### The right graphics card

30 December 2026, in Two Point Hospital on the same computer. The display of the game hangs on a GeForce RTX 5070, the second one on the integrated graphics, which Glint used to draw on. Three rounds of eleven seconds in turn, while someone played. Movement differs between the rounds, so these are ranges.

| | Before | After |
| --- | --- | --- |
| Drawing thread, cycles per frame | 916,000 to 1,220,000 | 702,000 to 794,000 |
| Caret thread, million cycles per second | 25 to 33 | 0 |
| GPU, Glint | 1.9 to 5.4% of the integrated one | 0.3 to 0.8% of the GeForce |
| GPU, compositor | 0.9 to 1.9% of the GeForce and 0.7 to 1.4% of the integrated one | 0.8 to 1.8% of the GeForce |
| Private working set in motion | 18.6 MB | 11.6 MB |
| Committed | 33 MB | 55 MB |
| Private working set after five minutes of rest | 16.5 MB | 3.8 MB, 9 MB committed |

- **Graphics card**: pictures drawn on another one than that of the display have to be copied over for each frame. The driver of the GeForce commits more memory, most of which is never touched.
- **Registry**: the size of the cursors was read for each frame, even with the shake effect turned off. This was 130,000 cycles.
- **Text cursor**: with "Extended app support" a moving mouse was enough to ask the application for its caret 30 times per second. Now that takes a key or a click, and games are left alone.
- **Long rest**: the driver of the GeForce wakes up a thread of its own, about 1.7 million cycles per second, as long as a program uses it. Opening it costs 500 million cycles and 0.2 seconds, so Glint lets go after five minutes.
- **What remains**: more than half of a frame is the commit that hands new pixels to the compositor. A composition swap chain costs the same.

### Flicker while typing

`cargo run --release -p glint --example typing`

Text fields hide the pointer during typing. With and without Glint its visibility changes once over 32 key presses. An early version that toggled the overlay window caused 50 changes, which is why the window now stays in place.

## Not measured

- The latency between a movement and the visible blur. That needs a high-speed camera. The native pointer is unaffected because the compositor draws it independently of Glint.
- Notebooks with two GPUs, scaling above 100% on the desktop, Windows 10 and battery use.
