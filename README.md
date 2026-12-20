# agl-slint-cluster

A digital instrument cluster written in [Rust](https://www.rust-lang.org/) and
[Slint](https://slint.dev/), built for
[Automotive Grade Linux](https://www.automotivelinux.org/). It renders straight
to KMS/DRM with the Skia renderer — no compositor — and runs on a range of AGL
boards. It was developed and verified on a FriendlyELEC NanoPC-T6 (Rockchip
RK3588, Mali-G610).

![screenshot](docs/screenshot.png)

## Repository layout

The `.slint` UI is language-agnostic, so it is shared across targets while each
target keeps its own thin application layer:

```
ui/          shared, language-agnostic UI (.slint + assets) -- the design lives here
can/         the CAN frame layout as a DBC, shared by every target (see docs/can.md)
docs/        the CAN and Kuksa/VSS interfaces of the cluster
rust/        Linux / AGL application
esp32p4/     Rust on ESP-IDF, for the Olimex ESP32-P4-PC (HDMI, software rendering)
esp32s3/     the same for the Waveshare ESP32-S3-AMOLED-1.91 (536x240 AMOLED, LiPo)
zephyr/      C++ on Zephyr RTOS            (planned)
baremetal/   no_std Rust on an MCU, e.g. Pico 2 / RP2350 (planned)
```

Only the small application layer (the `Telemetry` source and the glue that
writes properties) is per-target; the gauges, telltales and layout are reused.

## Features

- Two round gauges: a centre-zero power / charge meter with an EV-efficiency
  read-out on the left, and a speedometer on the right, both drawn as true
  circles with a soft glow.
- Battery and fuel gauges, average efficiency, drive time, odometer, range, and
  ADAS read-outs (lane assist, cruise, next turn).
- A top **telltale band**: standard warning and status lamps (headlights,
  parking brake, ABS, engine/MIL, oil, battery, seatbelt, door, cruise, lane)
  plus turn signals. Lamps only appear when lit, in their ISO colour with a
  soft halo, so the display stays clean.
- Real wall-clock time, and all on-screen text is translatable (`@tr()`).

## How it is put together

The rendering and the data are kept strictly apart, which makes the display easy
to drive from anything:

- `rust/src/telemetry.rs` — a plain `Telemetry` struct in physical / semantic units
  (km/h, 0..1 levels, lamp states), and a `TelemetrySource` trait with a single
  `poll(dt) -> Telemetry`.
- `rust/src/sim.rs` — the built-in demo source: one repeating drive cycle from which
  every reading is derived, the way the real signals relate to each other.
- `rust/src/main.rs` — `apply()` is the *only* place that turns a `Telemetry` frame
  into widgets (string formatting, dial-angle mapping, the clock). `select_source()`
  picks the source at runtime.
- `ui/*.slint` — the UI. `app-window.slint` is the single compiled entry point.

### Feeding real or emulated data

Implement `TelemetrySource` for your bus (CAN / VSS / DDS), a replay file, or an
emulator, and return it from `select_source()` in `rust/src/main.rs`. Nothing in the
UI has to change — it only ever reads properties. The `CLUSTER_SOURCE` environment
variable selects the source at runtime; it currently accepts only `sim`
(the built-in simulation), which is also the default.

## Building

Install Rust (https://www.rust-lang.org/learn/get-started), then:

### Desktop (development)

```sh
cd rust
cargo run                       # a normal window (winit + FemtoVG)
```

For a headless preview (e.g. over VNC), the `qt` feature runs under the Qt
backend instead:

```sh
cargo build --no-default-features --features qt   # in rust/
```

### On an AGL board (KMS/DRM + Skia)

```sh
cargo build --release --no-default-features --features device   # in rust/
```

The `device` feature uses the linuxkms backend with the Skia renderer, taking
the display directly (DRM master). Cross-compilation and image integration are
done with Yocto/OpenEmbedded (a `meta-` layer with a BitBake recipe); this
repository is the application source only.
`rust/Cargo.lock` pins the crate versions that CI builds and tests.
A recipe generates its crate list from it with `bitbake -c update_crates`.

> On AGL, the seamless boot-splash handover (rendering on a lease from
> `drm-lease-manager` instead of taking DRM master) is added when packaging the
> image. It is a deployment concern and deliberately kept out of the app.

### From a CAN bus

Set `CLUSTER_SOURCE=can` (or `can:<iface>`) and the cluster reads its signals
from a SocketCAN interface instead of the built-in simulation. It understands
the [AGL virtual car](https://git.automotivelinux.org/src/agl-dbc/) (agl-vcar)
messages that AGL's demos share, so AGL's CAN simulators drive it, plus its own
small frame layout for the fields agl-vcar has no message for. Both are
documented in [`docs/can.md`](docs/can.md), with a DBC for the latter in `can/`
for tools like cantools or SavvyCAN. To play with it without hardware, put the
simulation on a virtual bus:

```sh
sudo ip link add dev vcan0 type vcan && sudo ip link set up vcan0
CLUSTER_SOURCE=can:vcan0 cargo run &     # in rust/
cargo run --bin cansim                   # sends the drive cycle on vcan0
cansend vcan0 104#15                     # ..and poke at it: indicator, low beam, parking brake
cansend vcan0 3E9#3200                   # ..or as the AGL virtual car: PT_VehicleSpeed 100 km/h
```

### From a Kuksa databroker (VSS)

Set `CLUSTER_SOURCE=kuksa` (or `kuksa:<url>`) and the cluster subscribes to
the [Eclipse Kuksa](https://eclipse-kuksa.github.io/kuksa-website/) databroker
that AGL ships, reading its signals by their VSS names (`Vehicle.Speed`,
`Vehicle.Body.Lights.Beam.Low.IsOn`, ...). The mapping is in
[`docs/kuksa.md`](docs/kuksa.md), with the TLS and token settings that
AGL's broker requires. With a broker in a container, `kuksasim`
plays the vehicle:

```sh
docker run --rm -p 55555:55555 ghcr.io/eclipse-kuksa/kuksa-databroker:0.6.0 --insecure
CLUSTER_SOURCE=kuksa cargo run &         # in rust/
cargo run --bin kuksasim                 # publishes the drive cycle as VSS signals
```

### From a real car (OBD-II)

Set `CLUSTER_SOURCE=obd:bt:<address>` (or `obd:tcp:<host:port>`,
`obd:serial:<path>`) and the cluster polls an ELM327-compatible OBD-II dongle
for speed, fuel level, ambient temperature, the MIL and the odometer. Read
only. See [`docs/obd.md`](docs/obd.md).

### Deployment

`agl-slint-cluster.service` is a systemd unit that starts the cluster on the board. It sets
the linuxkms backend and the DRM lease name, and orders itself after the
`drm-lease-manager` and boot-splash services. It ships without systemd
sandboxing (`ProtectSystem`, `NoNewPrivileges`, ...); add those for a
production image.

## Credits and license

The Rust and Slint source is original work under the **MIT** license (see
`LICENSE`). The bundled telltale icons come from the Automotive Grade Linux
cluster demo and remain under the **Apache License 2.0**
(`ui/assets/telltales/LICENSE`). See [`CREDITS.md`](CREDITS.md) for the full
attribution of all third-party assets.
