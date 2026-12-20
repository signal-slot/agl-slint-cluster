// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! The firmware draws the cluster as two fixed layers and a live one
//! (`../src/main.rs`). This runs that same scheme here, without the board, for
//! a few seconds of dials sweeping back and forth, and after every frame
//! compares it with the whole UI rendered in one pass. They must agree: a
//! difference is a part left behind by an earlier frame, a part missing, or a
//! layer in the wrong order.
//!
//! `PROFILE=1 ./run.sh` skips the comparison and runs the layered frames
//! alone, many times over, for a profiler: the board's cost is CPU time, and
//! this spends it in the same places.
//!
//! `./run.sh` -- exits non-zero and writes `layered.ppm` / `reference.ppm` for
//! the first frame that differs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};

#[path = "../../src/layers.rs"]
mod layers;
#[path = "../../src/second_core.rs"]
mod second_core;
use layers::{AboveLayer, Frame, Overlay, OverlaySheet, rects};

/// The ESP32-P4-PC: 1280x480 of its HDMI screen, 24-bit.
#[cfg(not(board_s3))]
mod board {
    pub use crate::layers::Bgr888 as Pixel;
    use slint::platform::software_renderer::RenderingRotation;

    pub const NAME: &str = "p4";
    /// The window as the UI sees it.
    pub const WINDOW: (u32, u32) = (1280, 480);
    /// The buffer it is rendered into: pixels to a line, and lines.
    pub const WIDTH: usize = 1280;
    pub const HEIGHT: usize = 480;
    pub const ROTATION: RenderingRotation = RenderingRotation::NoRotation;

    pub fn rgb(p: &Pixel) -> [u8; 3] {
        [p.r, p.g, p.b]
    }
}

/// The Waveshare ESP32-S3-AMOLED-1.91: 536x201 of its screen, which is 240
/// pixels wide and 536 high, so the window is rendered turned; 16-bit.
#[cfg(board_s3)]
mod board {
    pub use slint::platform::software_renderer::Rgb565BigEndianPixel as Pixel;
    use slint::platform::software_renderer::RenderingRotation;

    pub const NAME: &str = "s3";
    pub const WINDOW: (u32, u32) = (536, 201);
    pub const WIDTH: usize = 201;
    pub const HEIGHT: usize = 536;
    pub const ROTATION: RenderingRotation = RenderingRotation::Rotate90;

    pub fn rgb(p: &Pixel) -> [u8; 3] {
        let v = u16::from_be(p.0);
        [((v >> 11) << 3) as u8, (((v >> 5) & 0x3f) << 2) as u8, ((v & 0x1f) << 3) as u8]
    }
}

use board::{HEIGHT, Pixel, WIDTH};

/// A black pixel.
fn black() -> Pixel {
    <Pixel as slint::platform::software_renderer::TargetPixel>::from_rgb(0, 0, 0)
}

slint::include_modules!();

/// Blending the layers one after the other rounds differently from blending
/// every item in turn, by a level or two per channel.
const TOLERANCE: u8 = 3;

thread_local! { static NOW_MS: Cell<u64> = const { Cell::new(0) }; }

struct Host(Rc<MinimalSoftwareWindow>);

impl Platform for Host {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    // A clock that only the frame loop advances, so every run is the same.
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(NOW_MS.get())
    }
}

/// Render the window once, completely, with only `pass` of the UI visible.
fn render_whole(
    ui: &AppWindow,
    window: &MinimalSoftwareWindow,
    pass: i32,
    render: impl FnOnce(&slint::platform::software_renderer::SoftwareRenderer),
) {
    ui.global::<RenderPass>().set_pass(pass);
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut render = Some(render);
    window.draw_if_needed(|renderer| {
        renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
        (render.take().expect("one draw"))(renderer)
    });
    assert!(render.is_none(), "the layer was not drawn");
}

const FRAMES: usize = 300;
/// Every how many frames one is compared.
const SAMPLE: usize = 3;

/// The inputs of frame `frame`, and 20 ms of time: dials sweeping through
/// their ranges (the power meter through zero), lamps and texts changing,
/// level bars moving.
fn drive(ui: &AppWindow, frame: usize) {
    let t = frame as f32 / FRAMES as f32;
    ui.set_speed(120.0 + 118.0 * (t * 13.0).sin());
    ui.set_charge_angle(135.0 * (t * 9.0).cos());
    ui.set_efficiency_percent(70.0 + 25.0 * (t * 5.0).sin());
    ui.set_battery_level(0.5 + 0.4 * (t * 3.0).sin());
    ui.set_fuel_level(t);
    ui.set_turn_right_on(frame / 8 % 2 == 0);
    ui.set_tt_engine((frame / 40 % 3) as i32);
    ui.set_drive_time(format!("00:{:02}", frame % 60).into());
    ui.set_lta_on(frame / 50 % 2 == 0);
    NOW_MS.set(NOW_MS.get() + 20);
    slint::platform::update_timers_and_animations();
}

/// Bring the UI to the same state before each of the two runs: the first
/// frame's inputs, with every animation run to its end.
fn settle(ui: &AppWindow) {
    for _ in 0..100 {
        drive(ui, 0);
    }
}

fn write_ppm(name: &str, pixels: &[Pixel]) {
    let mut out = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    out.extend(pixels.iter().flat_map(board::rgb));
    std::fs::write(name, out).expect("write the image");
}

fn main() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(slint::PhysicalSize::new(board::WINDOW.0, board::WINDOW.1));
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: board::WINDOW.0 as f32 / 1920.0,
    });
    window.request_redraw();
    window.draw_if_needed(|renderer| renderer.set_rendering_rotation(board::ROTATION));
    slint::platform::set_platform(Box::new(Host(window.clone()))).unwrap();
    // As the firmware: the arcs on two threads. `ONE_THREAD=1` leaves that
    // out, to tell a mistake in the sharing from one in the drawing.
    if std::env::var("ONE_THREAD").is_err() {
        second_core::start();
    }
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();

    // The two fixed layers, as in the firmware.
    let mut below = vec![black(); WIDTH * HEIGHT];
    render_whole(&ui, &window, 1, |renderer| {
        renderer.render(&mut below, WIDTH);
    });
    let above = {
        let mut sheet = vec![Overlay::default(); WIDTH * HEIGHT];
        render_whole(&ui, &window, 3, |renderer| {
            renderer.render_into_buffer(&mut OverlaySheet { pixels: &mut sheet, width: WIDTH });
        });
        AboveLayer::from_pixels(&sheet, WIDTH)
    };

    // The reference first: the same frames with all of the UI drawn in one
    // pass, whole, every time.
    ui.global::<RenderPass>().set_pass(0);
    let mut reference = Vec::new();
    let mut whole = vec![black(); WIDTH * HEIGHT];
    settle(&ui);
    for frame in 0..(if std::env::var("PROFILE").is_ok() { 0 } else { FRAMES }) {
        drive(&ui, frame);
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut whole, WIDTH);
        });
        if frame % SAMPLE == 0 {
            reference.push(whole.clone());
        }
    }

    // Then the firmware's way: two frame buffers that alternate, both starting
    // as the fixed layers, and only the live layer rendered, only where
    // something changed.
    let mut start = below.clone();
    for (y, line) in start.chunks_exact_mut(WIDTH).enumerate() {
        above.blend_line(y, 0, WIDTH, line);
    }
    let mut buffers = [start.clone(), start];
    ui.global::<RenderPass>().set_pass(2);
    settle(&ui);
    window.draw_if_needed(|renderer| {
        renderer.set_repaint_buffer_type(RepaintBufferType::SwappedBuffers)
    });
    window.request_redraw();

    let mut worst = 0u8;
    let mut repainted = 0usize;
    for frame in 0..(if std::env::var("PROFILE").is_ok() { 6000 } else { FRAMES }) {
        drive(&ui, frame % FRAMES);
        let back = frame % 2;
        window.draw_if_needed(|renderer| {
            let band = &mut buffers[back][..];
            let mut frame = Frame { band, below: &below, width: WIDTH };
            let dirty = renderer.render_into_buffer(&mut frame);
            frame.blend_above(&above, &dirty);
            repainted += rects(&dirty).map(|(_, _, w, h)| w * h).sum::<usize>();
        });
        if frame % SAMPLE != 0 || std::env::var("PROFILE").is_ok() {
            continue;
        }
        let expected = &reference[frame / SAMPLE];
        let difference = buffers[back]
            .iter()
            .zip(expected)
            .map(|(a, b)| {
                let (a, b) = (board::rgb(a), board::rgb(b));
                (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap()
            })
            .max()
            .unwrap();
        worst = worst.max(difference);
        if difference > TOLERANCE {
            write_ppm("layered.ppm", &buffers[back]);
            write_ppm("reference.ppm", expected);
            eprintln!("frame {frame}: a pixel differs by {difference} levels (see layered.ppm, reference.ppm)");
            std::process::exit(1);
        }
    }
    println!(
        "{}: {} of {FRAMES} frames compared, all agree with a single-pass rendering \
         (largest difference {worst} of 255); {} of {} pixels repainted per frame",
        board::NAME,
        reference.len(),
        repainted / FRAMES,
        WIDTH * HEIGHT
    );
}
