// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

fn main() {
    // Linker arguments and cfgs from the ESP-IDF build that esp-idf-sys ran.
    embuild::espidf::sysenv::output();

    // The design canvas is 1920x720 and the screen 536 pixels long: the window
    // is the canvas at that scale, 536x201 (see main.rs, and ../esp32p4/build.rs
    // for why it is the window's scale factor that does this, and for the
    // fonts).
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        .with_scale_factor(536.0 / 1920.0)
        .with_sdf_fonts(true);
    slint_build::compile_with_config("../ui/app-window.slint", config).expect("Slint build failed");
}
