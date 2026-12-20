# Credits and third-party assets

The Rust and Slint source in this repository is original work, released under
the MIT license (see `LICENSE`).

Some bundled assets originate elsewhere:

- **Telltale icons** (`ui/assets/telltales/AGL_Icons_*.svg`) come from the
  [Automotive Grade Linux](https://www.automotivelinux.org/) instrument-cluster
  demo (`agl-cluster-demo-vis`, upstream at git.automotivelinux.org; mirror:
  https://github.com/xen-troops/agl-cluster-demo-vis), and remain licensed under
  the **Apache License 2.0** (Copyright the AGL contributors / Konsulko Group).
  A copy of that license (the canonical Apache-2.0 text) is in
  `ui/assets/telltales/LICENSE`.

  **Modifications:** the base grey glyphs are unchanged from upstream. The
  ISO-colour variants (`*_red`, `*_amber`, `*_green`, `*_white`, `*_blue`) are
  derivative works produced here by recolouring the SVG fill; they are likewise
  Apache-2.0. The MIT license of this repository covers the original Rust/Slint
  source only, **not** these icons.

- **Backdrop plate** (`ui/assets/backdrop-plate.png`) is an AI-generated image
  used as the dark cluster housing / road scene. The gauge rings, ticks, value
  arcs, numbers and telltales on top of it are all drawn by the application.

- **Ring glow** (`ui/assets/ring-left.svg`, `ring-right.svg`) is generated
  (perfect-circle arcs with a Gaussian-blur glow) and is original to this repo.

- **Kuksa protocol definitions** (`rust/proto/kuksa/val/v2/*.proto`) are
  vendored unchanged from the [Eclipse Kuksa](https://github.com/eclipse-kuksa/kuksa-databroker)
  project (Copyright the Eclipse Foundation contributors) under the
  **Apache License 2.0**; the `kuksa` telemetry source compiles them at build
  time. The MIT license of this repository does not cover them.

- **AGL virtual car CAN signals** (`rust/src/vcar.rs`) implement the message
  layout published by the [Automotive Grade Linux](https://www.automotivelinux.org/)
  `src/agl-dbc` project (`agl-vcar.dbc` and its `doc/`). The DBC file itself
  is not bundled; the code here is original and MIT like the rest of the
  source.

- **Slint crates, modified** (`esp32p4/vendor/i-slint-core`,
  `esp32p4/vendor/i-slint-renderer-software`) are the crates of those names,
  version 1.19.1, from crates.io, with the changes that
  `esp32p4/vendor/README.md` describes and the two `.patch` files hold. They
  remain under Slint's licenses, **GPL-3.0-only OR
  LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0** (the
  texts are in each crate's `LICENSES/`). The ESP32 targets build with them;
  the MIT license of this repository does not cover them.

- **Display drivers** (`esp32p4/components/esp_lcd_lt8912b`, Espressif's
  LT8912B driver 0.2.1 as vendored by Olimex's ESP32-P4-PC demo, and
  `esp32s3/components/esp_lcd_sh8601`, Espressif's SH8601 driver 1.0.0 as
  copied in Waveshare's examples) remain under the **Apache License 2.0**
  (`license.txt` in each directory).

- [Slint](https://slint.dev/) provides the UI toolkit. See its own licensing.
