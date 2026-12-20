// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

fn main() {
    // Linker arguments and cfgs from the ESP-IDF build that esp-idf-sys ran.
    embuild::espidf::sysenv::output();

    // The design canvas is 1920x720 and the HDMI mode 1280x720, so the window
    // is the canvas at 2/3 scale: 1280x480, letterboxed (see main.rs).
    // AppWindow would scale the canvas itself with `transform-scale`, but the
    // software renderer does not implement that; the window's scale factor
    // does the same job. Telling the compiler lets it pre-render the SVGs at
    // the size they are shown at.
    //
    // Signed-distance-field glyphs, because the plain pre-rendered ones only
    // come in the sizes the compiler finds for the regular weight: the light
    // digits (speed, efficiency) fell back to a small size.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        .with_scale_factor(1280.0 / 1920.0)
        .with_sdf_fonts(true);
    slint_build::compile_with_config("../ui/app-window.slint", config).expect("Slint build failed");
}
