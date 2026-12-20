# ESP32-S3 target

The cluster on a [Waveshare ESP32-S3-AMOLED-1.91](https://www.waveshare.com/wiki/ESP32-S3-AMOLED-1.91)
(ESP32-S3R8, 8 MB PSRAM, 16 MB flash, a 536x240 AMOLED, a LiPo connector).

It is the [ESP32-P4 target](../esp32p4) with another screen: the layers, the
second core, the changes to Slint (`../esp32p4/vendor`) and most of the source
(`../esp32p4/src/{common,layers,second_core}.rs`) are that target's, used from
there. Read its README first. What is this board's own:

- **The screen.** An RM67162 AMOLED controller on QSPI, driven with
  Espressif's SH8601 driver as in Waveshare's examples
  (`components/esp_lcd_sh8601`, their copy of version 1.0.0, Apache-2.0; pins
  and initialisation in `components/board/board.c`). The panel keeps what it
  is sent, so a frame is one buffer, and only the rectangles that changed are
  sent -- widened to even coordinates, which is all this controller takes.
- **The size.** The design is 1920x720 and the screen 536 pixels long, so it
  is shown at 0.28 scale: 536x201, with a black bar above and below. The
  labels are a few pixels high; the dials and the large digits read.
- **The orientation.** The panel is wired upright (240 wide, 536 high). The
  window is rendered turned by a quarter (`ROTATION` in `src/main.rs`); if the
  picture is upside down for how the board sits, make that `Rotate270`.
- **The battery.** The cluster's battery gauge shows the board's LiPo cell:
  its voltage is on ADC1 channel 0 through a divider, read once a second and
  mapped linearly from 3.30 V (empty) to 4.15 V (full). That is rough -- a
  LiPo's voltage is not linear in its charge, and it reads high while
  charging. Nothing has to be switched for the board to run from the cell.

- **The power switch.** The board has none; its two buttons are RST and BOOT.
  Holding BOOT for a third of a second turns the board "off": the panel is
  blanked and the chip put into deep sleep. Pressing BOOT again wakes it,
  which is a restart. (The USB serial port goes away while it sleeps.)

About 30 frames per second: 21 to 25 ms to render a frame and 6 to 7 ms to
send it. The console prints both, and the cell's voltage, every five seconds.

## Build and flash

As for the ESP32-P4 target, whose ESP-IDF this one uses (build that first, or
the first build here downloads ESP-IDF into `../esp32p4/.embuild`):

```sh
./flash.sh -m        # build, flash over the USB-C port, open the console
```

`../esp32p4/check/run.sh` checks the rendering on a workstation; `BOARD=s3`
makes it this board's (turned, 16-bit).

One expression in the shared UI is written around a compiler bug of this
target: Espressif's Xtensa back end cannot compile a choice between the float
constants 0 and 1 ("Cannot select ... PCREL_WRAPPER TargetConstantPool"), at
any optimisation level. See `opacity` in `ui/telltales.slint`.
