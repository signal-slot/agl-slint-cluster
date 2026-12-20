// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! The cluster on an Olimex ESP32-P4-PC: the shared `ui/` rendered by Slint's
//! software renderer straight into the HDMI frame buffers, driven by the same
//! `Telemetry` simulation as the Linux application.

use std::time::{Duration, Instant};

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};

// The data half of the cluster is the Linux application's, file for file.
#[path = "../../rust/src/sim.rs"]
mod sim;
#[path = "../../rust/src/telemetry.rs"]
mod telemetry;

mod common;
mod layers;
mod second_core;

use common::{Board, apply, render_layer};
use layers::{AboveLayer, Bgr888, Frame, Overlay, OverlaySheet};
use sim::SimSource;
use telemetry::TelemetrySource;

slint::include_modules!();

const WIDTH: usize = esp_idf_sys::HDMI_WIDTH as usize;
const _: () = assert!(size_of::<Bgr888>() == esp_idf_sys::HDMI_BYTES_PER_PIXEL as usize);
const HEIGHT: usize = esp_idf_sys::HDMI_HEIGHT as usize;

/// The design canvas is 1920x720 logical pixels (`ui/theme.slint`). The window
/// is exactly that, so the UI's own `transform-scale` -- which the software
/// renderer ignores -- comes out as 1, and the window's scale factor shrinks it
/// to the width of the screen instead: 1280x480, with a black bar above and
/// below. `build.rs` gives the compiler the same factor.
const CANVAS_WIDTH: usize = 1920;
const CANVAS_HEIGHT: usize = 720;
const SCALE_FACTOR: f32 = WIDTH as f32 / CANVAS_WIDTH as f32;
const WINDOW_HEIGHT: usize = CANVAS_HEIGHT * WIDTH / CANVAS_WIDTH;
/// First screen line of the window.
const TOP: usize = (HEIGHT - WINDOW_HEIGHT) / 2;

/// While animating, how often the main loop pauses for a millisecond to let
/// the idle task run. Zero is "after every frame".
const PAUSE_EVERY: Duration = Duration::ZERO;

fn main() {
    esp_idf_sys::link_patches();

    let (mut fb0, mut fb1) = (core::ptr::null_mut::<u8>(), core::ptr::null_mut::<u8>());
    let err = unsafe { esp_idf_sys::hdmi_init(&mut fb0, &mut fb1) };
    assert_eq!(err, esp_idf_sys::ESP_OK, "HDMI bring-up failed");
    // SAFETY: hdmi_init returned two distinct WIDTH x HEIGHT buffers of 3-byte
    // pixels that live for as long as the panel, i.e. for ever. Bgr888 has
    // alignment 1.
    let mut buffers: [&'static mut [Bgr888]; 2] = unsafe {
        [
            core::slice::from_raw_parts_mut(fb0.cast(), WIDTH * HEIGHT),
            core::slice::from_raw_parts_mut(fb1.cast(), WIDTH * HEIGHT),
        ]
    };

    // Layers are rendered whole; frames, later, only where something changed.
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(slint::PhysicalSize::new(WIDTH as u32, WINDOW_HEIGHT as u32));
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: SCALE_FACTOR,
    });
    let start = Instant::now();
    slint::platform::set_platform(Box::new(Board { window: window.clone(), start }))
        .expect("the Slint platform is set once");

    // The arcs are drawn on both cores from here on.
    second_core::start();

    let ui = AppWindow::new().expect("create the cluster window");
    ui.show().expect("show the cluster window");

    // Redrawing the backdrop, 106 graduations and every label for each frame
    // of a moving dial is most of a frame's work, and none of it changes. So
    // the UI is drawn as three layers (RenderPass in ui/theme.slint): what
    // lies under the moving parts and what lies over them are rendered once,
    // here, and a frame is then only the moving parts between the two.
    let mut below = vec![Bgr888::default(); WIDTH * WINDOW_HEIGHT];
    render_layer(&ui, &window, 1, |renderer| {
        renderer.render(&mut below, WIDTH);
    });
    let above = {
        let mut sheet = vec![Overlay::default(); WIDTH * WINDOW_HEIGHT];
        render_layer(&ui, &window, 3, |renderer| {
            renderer.render_into_buffer(&mut OverlaySheet { pixels: &mut sheet, width: WIDTH });
        });
        AboveLayer::from_pixels(&sheet, WIDTH)
    };
    ui.global::<RenderPass>().set_pass(2);

    // Both frame buffers start as the two fixed layers, so a frame only ever
    // has to repair what moved. The buffers alternate, so each is a frame
    // behind when it comes back: with SwappedBuffers Slint also repaints what
    // changed in the frame before.
    for buffer in &mut buffers {
        let band = &mut buffer[TOP * WIDTH..(TOP + WINDOW_HEIGHT) * WIDTH];
        band.copy_from_slice(&below);
        for (y, line) in band.chunks_exact_mut(WIDTH).enumerate() {
            above.blend_line(y, 0, WIDTH, line);
        }
    }
    window.draw_if_needed(|renderer| {
        renderer.set_repaint_buffer_type(RepaintBufferType::SwappedBuffers)
    });
    // That consumed the pending redraw without drawing; ask again, or nothing
    // would ever be rendered (and so nothing would ever become dirty).
    window.request_redraw();

    // 20 Hz of data, as on Linux; the UI interpolates between the updates.
    let period = Duration::from_millis(50);
    let mut source = SimSource::new();
    let mut ticks: u64 = 0;
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, period, move || {
        let Some(ui) = weak.upgrade() else { return };
        let frame = source.poll(period.as_secs_f32());
        // Turn-signal blink, about 1.25 Hz.
        let blink = (ticks / 8).is_multiple_of(2);
        apply(&ui, &frame, blink, start.elapsed());
        ticks += 1;
    });

    let mut back = 1; // buffers[0] is on screen after hdmi_init
    let mut frames = 0u32;
    let mut render_time = Duration::ZERO;
    let mut report = Instant::now();
    let mut last_pause = Instant::now();
    loop {
        slint::platform::update_timers_and_animations();

        window.draw_if_needed(|renderer| {
            let t0 = Instant::now();
            // The window is the middle band of the screen; the bars stay black.
            let band = &mut buffers[back][TOP * WIDTH..(TOP + WINDOW_HEIGHT) * WIDTH];
            let mut frame = Frame { band, below: &below, width: WIDTH };
            let dirty = renderer.render_into_buffer(&mut frame);
            frame.blend_above(&above, &dirty);
            render_time += t0.elapsed();
            frames += 1;

            let y0 = TOP as i32 + dirty.bounding_box_origin().y;
            let y1 = y0 + dirty.bounding_box_size().height as i32;
            let ptr = buffers[back].as_ptr().cast::<u8>();
            let err = unsafe { esp_idf_sys::hdmi_present(ptr, y0, y1) };
            assert_eq!(err, esp_idf_sys::ESP_OK, "HDMI present failed");
            back = 1 - back;
        });

        if report.elapsed() >= Duration::from_secs(5) {
            if frames > 0 {
                println!(
                    "{:.1} fps, {:.1} ms/frame to render",
                    frames as f32 / report.elapsed().as_secs_f32(),
                    render_time.as_secs_f32() * 1000.0 / frames as f32
                );
            }
            (frames, render_time, report) = (0, Duration::ZERO, Instant::now());
        }

        // An animation wants the next frame at once; otherwise sleep until the
        // next timer is due. While animating, the pause that lets the idle
        // task run is only taken a few times a second: at 50 frames a second
        // a millisecond per frame would be one frame in twenty.
        if !window.has_active_animations() {
            let pause = slint::platform::duration_until_next_timer_update()
                .unwrap_or(period)
                .clamp(Duration::from_millis(1), period);
            std::thread::sleep(pause);
            last_pause = Instant::now();
        } else if last_pause.elapsed() >= PAUSE_EVERY {
            std::thread::sleep(Duration::from_millis(1));
            last_pause = Instant::now();
        }
    }
}
