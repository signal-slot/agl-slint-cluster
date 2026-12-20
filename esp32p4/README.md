# ESP32-P4 target

The cluster on an [Olimex ESP32-P4-PC](https://github.com/OLIMEX/ESP32-P4-PC)
(ESP32-P4, 32 MB PSRAM, 16 MB flash, HDMI out). There is no GPU: Slint's
**software renderer** draws the shared [`../ui`](../ui) into the HDMI frame
buffer, and the built-in drive-cycle simulation of the Linux application
(`../rust/src/sim.rs`, used as is) supplies the data.

It is Rust on ESP-IDF (`std`), not bare metal: ESP-IDF has the MIPI-DSI host
and the driver for the board's LT8912B HDMI bridge.

## Build and flash

Needs Espressif's Rust toolchain ([`espup install`](https://github.com/esp-rs/espup)),
`ldproxy` and `espflash` (`cargo install ldproxy espflash`). ESP-IDF v5.5.5 and
its compilers are downloaded into `.embuild/` by the first build (a few GB, and
several minutes).

```sh
./flash.sh -m        # build, flash over the USB-C port, open the console
```

`PORT=/dev/ttyACM1 ./flash.sh` picks another serial port. The console prints
the frame rate every five seconds.

If an editor runs rust-analyzer on this directory during the *first* build, the
two install ESP-IDF's tools at the same time and corrupt them (`cannot find
crt0.o`). Delete `.embuild/espressif/tools/riscv32-esp-elf` and build again.

## What is on the screen

- HDMI 1280x720@60 through the LT8912B, with the timing of Olimex's
  `p4_board_demo`. It is not the standard 720p timing (80 MHz pixel clock), so
  a monitor may refuse it.
- The design is 1920x720, so it is shown at 2/3 scale: 1280x480 with a black
  bar above and below.
- 40 to 57 frames per second on a revision 1.3 chip (360 MHz, both cores):
  16 to 25 ms a frame, slowest when the speedometer's arc is long.
- The board resets on brown-out now and then when powered from a PC's USB
  port, more often the harder both cores work, and does not always come back
  without being replugged. Give it a supply that holds its voltage.

## How it is put together

- `components/hdmi/` -- the HDMI bring-up in C (it is all `esp_lcd`
  configuration macros), behind `hdmi_init` and `hdmi_present`.
- `components/esp_lcd_lt8912b/` -- Espressif's LT8912B driver 0.2.1, as vendored
  by Olimex's demo (Apache-2.0).
- `src/main.rs` -- the Slint platform, the event loop and `apply()`. Frames
  are drawn into the DSI host's two frame buffers in turn and swapped in.
- `src/layers.rs` -- the pixels of the layered rendering described below.
- `src/second_core.rs` -- a thread on the second core that takes half of the
  arcs' rasterising and painting.
- `check/` -- runs that layered rendering on a workstation and compares every
  frame with the UI rendered in one pass (`check/run.sh`). There is no other
  way to see that a frame on the board is the frame the design asks for.
- `vendor/` -- Slint's software renderer and core, with four changes to how
  much a moving `Path` makes them repaint; see
  [`vendor/README.md`](vendor/README.md).
- `build.rs` -- compiles the UI with its images and fonts embedded for the
  software renderer.

Three things differ from the Linux build because of the software renderer:

- **Layers.** Redrawing everything under a moving dial -- the backdrop, 106
  graduations, every label -- took 100 ms a frame, and none of it changes.
  Every item of the UI is tagged with a layer (`RenderPass` in
  `ui/theme.slint`): `below` and `above` are what never changes, under and
  over the moving parts, and `live` is the moving parts. At start-up the board
  renders `below` and `above` once and keeps the pixels. A frame is then:
  copy `below` where something changed, render `live` on it, lay `above` over
  it -- and "where something changed" is a few small rectangles around the
  arcs and the digits, which is what the changes in `vendor/` are for. A property that only a fixed layer shows (`brand`) is therefore read
  once, at start-up.
- It has no `transform-scale`, which `AppWindow` uses to fit the canvas to the
  panel. The window is made 1920x720 logical pixels with a scale factor of 2/3
  instead, so that scale is 1.
- Fonts are embedded as signed distance fields; the plain pre-rendered glyphs
  came out small for the light weights.

The clock starts at 12:34 on every boot: nothing sets the time.

On one core a frame goes, roughly: 4 ms outlining the 13 arcs, 3 to 11 ms
painting them (the conic gradients, by the row), 2 ms of text, 2 ms copying
`below`, and the rest -- about half of a quiet frame -- walking the item tree
and evaluating bindings. The second core takes half of the first two; the rest
is Slint's own, and single-threaded.

## Settings that matter (`sdkconfig.defaults`)

- `CONFIG_SPIRAM_XIP_FROM_PSRAM`: code and the embedded backdrop are copied to
  PSRAM at boot. Read from the flash (40 MHz DIO) a frame took 550 ms.
- `CONFIG_CACHE_L2_CACHE_256KB`: 512 KB leaves too little internal RAM (the
  cache is carved out of it), and the first mutex allocation fails -- also
  with the application's heap moved to PSRAM.
- `CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL=256`: the 370 KB of internal RAM are
  for small things that are touched all the time, everything else goes to
  PSRAM. With the default of 16 KB the internal RAM is full once the layers
  are rendered (6 KB left at worst), and frames take a fifth longer; with
  everything in PSRAM, a tenth longer. Measured with both cores in use, where
  the second thread's 64 KB stack makes the shortage worse.
- `CONFIG_ESP32P4_SELECTS_REV_LESS_V3`: the board's chip is revision 1.3.
