// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

fn main() {
    // The board whose rendering is checked: BOARD=p4 (the default) or s3. The
    // scale factor is the board's, as in its build.rs.
    println!("cargo:rerun-if-env-changed=BOARD");
    println!("cargo:rustc-check-cfg=cfg(board_s3)");
    let scale_factor = match std::env::var("BOARD").as_deref() {
        Ok("s3") => {
            println!("cargo:rustc-cfg=board_s3");
            536.0 / 1920.0
        }
        Ok("p4") | Err(_) => 1280.0 / 1920.0,
        Ok(other) => panic!("BOARD={other}: p4 or s3"),
    };
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        .with_scale_factor(scale_factor)
        .with_sdf_fonts(true);
    slint_build::compile_with_config("../../ui/app-window.slint", config).expect("Slint build failed");
}
