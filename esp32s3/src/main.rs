// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! The cluster on a Waveshare ESP32-S3-AMOLED-1.91: the shared `ui/` rendered
//! by Slint's software renderer and sent to the 536x240 AMOLED over QSPI,
//! driven by the same `Telemetry` simulation as the Linux application -- except
//! for the battery gauge, which shows the board's own LiPo cell. The BOOT
//! button turns it off and on.
//!
//! The rendering is the ESP32-P4 target's (`../esp32p4`): its layers, its use
//! of the second core and its changes to Slint. What differs is the screen.

use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType, Rgb565BigEndianPixel,
};

// The data half of the cluster is the Linux application's, file for file.
#[path = "../../rust/src/sim.rs"]
mod sim;
#[path = "../../rust/src/telemetry.rs"]
mod telemetry;

// The rendering half is the ESP32-P4 target's.
#[path = "../../esp32p4/src/common.rs"]
mod common;
#[path = "../../esp32p4/src/layers.rs"]
mod layers;
#[path = "../../esp32p4/src/second_core.rs"]
mod second_core;

use common::{Board, apply, render_layer};
use layers::{AboveLayer, Frame, Overlay, OverlaySheet, rects};
use sim::SimSource;
use telemetry::TelemetrySource;

slint::include_modules!();

/// A pixel as the panel takes it: RGB565, high byte first.
type Pixel = Rgb565BigEndianPixel;

/// The design canvas is 1920x720 logical pixels (`ui/theme.slint`), and the
/// window is exactly that (see `../esp32p4/src/main.rs` for why), scaled to
/// the length of the screen: 536x201 of its 536x240.
const CANVAS_WIDTH: usize = 1920;
const CANVAS_HEIGHT: usize = 720;
const WINDOW_WIDTH: usize = esp_idf_sys::AMOLED_HEIGHT as usize;
const WINDOW_HEIGHT: usize = CANVAS_HEIGHT * WINDOW_WIDTH / CANVAS_WIDTH;
const SCALE_FACTOR: f32 = WINDOW_WIDTH as f32 / CANVAS_WIDTH as f32;

/// The panel is wired upright, 240 wide and 536 high, so the window is
/// rendered turned by a quarter: its 536 columns are the panel's lines, and a
/// line of the buffers here is the window's 201 lines across.
const ROTATION: RenderingRotation = RenderingRotation::Rotate90;
const WIDTH: usize = WINDOW_HEIGHT;
const LINES: usize = WINDOW_WIDTH;

/// The cell's voltage when it is empty and when it is full, in millivolts.
const BATTERY_EMPTY: f32 = 3300.0;
const BATTERY_FULL: f32 = 4150.0;

/// How long the BOOT button has to be held to turn the board off: long enough
/// not to be a knock, short enough to feel like a switch.
const BUTTON_HOLD: Duration = Duration::from_millis(300);

/// Send a part of the frame to the panel.
fn send(frame: &[Pixel], (x, y, w, h): (usize, usize, usize, usize)) {
    let err = unsafe {
        esp_idf_sys::amoled_draw(
            frame.as_ptr().cast(),
            WIDTH as i32,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
        )
    };
    assert_eq!(err, esp_idf_sys::ESP_OK, "sending to the panel failed");
}

/// The cell's charge, 0 to 1, from its voltage, and the voltage in volts.
/// A rough reading: the voltage of a LiPo cell is not linear in its charge,
/// and it rises while the cell is being charged.
fn battery() -> Option<(f32, f32)> {
    let millivolts = unsafe { esp_idf_sys::battery_millivolts() };
    (millivolts > 0).then(|| {
        let level = (millivolts as f32 - BATTERY_EMPTY) / (BATTERY_FULL - BATTERY_EMPTY);
        (level.clamp(0.0, 1.0), millivolts as f32 / 1000.0)
    })
}

fn main() {
    esp_idf_sys::link_patches();

    let err = unsafe { esp_idf_sys::amoled_init() };
    assert_eq!(err, esp_idf_sys::ESP_OK, "panel bring-up failed");

    // Layers are rendered whole; frames, later, only where something changed.
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(slint::PhysicalSize::new(WINDOW_WIDTH as u32, WINDOW_HEIGHT as u32));
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: SCALE_FACTOR,
    });
    window.request_redraw();
    window.draw_if_needed(|renderer| renderer.set_rendering_rotation(ROTATION));
    let start = Instant::now();
    slint::platform::set_platform(Box::new(Board { window: window.clone(), start }))
        .expect("the Slint platform is set once");

    // The arcs are drawn on both cores from here on.
    second_core::start();

    let ui = AppWindow::new().expect("create the cluster window");
    ui.show().expect("show the cluster window");

    // The two fixed layers, rendered once (see ../esp32p4/src/main.rs).
    let black = <Pixel as slint::platform::software_renderer::TargetPixel>::from_rgb(0, 0, 0);
    let mut below = vec![black; WIDTH * LINES];
    render_layer(&ui, &window, 1, |renderer| {
        renderer.render(&mut below, WIDTH);
    });
    let above = {
        let mut sheet = vec![Overlay::default(); WIDTH * LINES];
        render_layer(&ui, &window, 3, |renderer| {
            renderer.render_into_buffer(&mut OverlaySheet { pixels: &mut sheet, width: WIDTH });
        });
        AboveLayer::from_pixels(&sheet, WIDTH)
    };
    ui.global::<RenderPass>().set_pass(2);

    // The frame starts as the two fixed layers and is only ever repaired where
    // something moved. The panel keeps what it is sent, so it is one buffer,
    // and what is sent is what was repaired.
    let mut frame = below.clone();
    for (y, line) in frame.chunks_exact_mut(WIDTH).enumerate() {
        above.blend_line(y, 0, WIDTH, line);
    }
    send(&frame, (0, 0, WIDTH, LINES));
    window.draw_if_needed(|renderer| {
        renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer)
    });
    // That consumed the pending redraw without drawing; ask again, or nothing
    // would ever be rendered (and so nothing would ever become dirty).
    window.request_redraw();

    // 20 Hz of data, as on Linux; the UI interpolates between the updates.
    let period = Duration::from_millis(50);
    let mut source = SimSource::new();
    let mut ticks: u64 = 0;
    let mut cell = battery();
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, period, move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut telemetry = source.poll(period.as_secs_f32());
        // The battery gauge is the board's own cell, read once a second.
        if ticks.is_multiple_of(20) {
            cell = battery();
        }
        if let Some((level, _)) = cell {
            telemetry.battery_level = level;
        }
        // Turn-signal blink, about 1.25 Hz.
        let blink = (ticks / 8).is_multiple_of(2);
        apply(&ui, &telemetry, blink, start.elapsed());
        ticks += 1;
    });

    let mut frames = 0u32;
    let mut render_time = Duration::ZERO;
    let mut send_time = Duration::ZERO;
    let mut report = Instant::now();
    let mut pressed_since: Option<Instant> = None;
    loop {
        slint::platform::update_timers_and_animations();

        window.draw_if_needed(|renderer| {
            let t0 = Instant::now();
            let mut target = Frame { band: &mut frame, below: &below, width: WIDTH };
            let dirty = renderer.render_into_buffer(&mut target);
            target.blend_above(&above, &dirty);
            let t1 = Instant::now();
            for rect in rects(&dirty) {
                send(&frame, rect);
            }
            render_time += t1 - t0;
            send_time += t1.elapsed();
            frames += 1;
        });

        if report.elapsed() >= Duration::from_secs(5) {
            if frames > 0 {
                let cell = battery()
                    .map(|(level, volts)| format!("{volts:.2} V ({:.0} %)", level * 100.0))
                    .unwrap_or_else(|| "not read".into());
                println!(
                    "{:.1} fps, {:.1} ms/frame to render, {:.1} ms to send; battery {cell}",
                    frames as f32 / report.elapsed().as_secs_f32(),
                    render_time.as_secs_f32() * 1000.0 / frames as f32,
                    send_time.as_secs_f32() * 1000.0 / frames as f32,
                );
            }
            (frames, render_time, send_time, report) =
                (0, Duration::ZERO, Duration::ZERO, Instant::now());
        }

        // The BOOT button is the power switch: held for a moment, it turns
        // the board "off" (deep sleep), and pressing it again turns it on.
        if unsafe { esp_idf_sys::button_pressed() } {
            let held = *pressed_since.get_or_insert_with(Instant::now);
            if held.elapsed() >= BUTTON_HOLD {
                println!("off (BOOT button); press it again to turn on");
                unsafe { esp_idf_sys::power_off() };
            }
        } else {
            pressed_since = None;
        }

        // An animation wants the next frame at once; otherwise sleep until the
        // next timer is due. Always sleep a little so the idle task runs.
        let pause = if window.has_active_animations() {
            Duration::from_millis(1)
        } else {
            slint::platform::duration_until_next_timer_update()
                .unwrap_or(period)
                .clamp(Duration::from_millis(1), period)
        };
        std::thread::sleep(pause);
    }
}
