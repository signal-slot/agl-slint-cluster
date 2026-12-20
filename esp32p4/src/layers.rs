// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! The pixels behind the three-layer rendering (see `main.rs`): the fixed
//! `above` layer and how it is laid over a frame, and the buffers Slint renders
//! the layers and the frames into. Nothing here touches the hardware or knows
//! the screen -- the pixel format and the width are the board's -- so the same
//! code serves every board, and is checked on a workstation against a
//! single-pass rendering of the UI.

use slint::platform::software_renderer::{
    PhysicalRegion, PremultipliedRgbaColor, TargetPixel, TargetPixelBuffer,
};

/// A frame buffer pixel of the ESP32-P4's DSI host: its RGB888 is blue, green,
/// red in memory.
#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // the other boards include this file for the rest of it
pub struct Bgr888 {
    pub b: u8,
    pub g: u8,
    pub r: u8,
}

impl TargetPixel for Bgr888 {
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let a = (u8::MAX - color.alpha) as u16;
        self.r = (self.r as u16 * a / 255) as u8 + color.red;
        self.g = (self.g as u16 * a / 255) as u8 + color.green;
        self.b = (self.b as u16 * a / 255) as u8 + color.blue;
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self { b, g, r }
    }
}

/// A pixel of the `above` layer: premultiplied colour with its coverage, so the
/// layer can be laid over whatever the frame holds.
#[derive(Clone, Copy, Default)]
pub struct Overlay {
    b: u8,
    g: u8,
    r: u8,
    a: u8,
}

impl TargetPixel for Overlay {
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let a = (u8::MAX - color.alpha) as u16;
        self.r = (self.r as u16 * a / 255) as u8 + color.red;
        self.g = (self.g as u16 * a / 255) as u8 + color.green;
        self.b = (self.b as u16 * a / 255) as u8 + color.blue;
        self.a = (self.a as u16 * a / 255) as u8 + color.alpha;
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self { b, g, r, a: u8::MAX }
    }

    fn background() -> Self {
        Self::default()
    }
}

/// The `above` layer as it was rendered once: for every line of the window,
/// the runs of pixels that are not fully transparent. The graduations are
/// thin, so this is a small fraction of the window.
///
/// Three flat arrays rather than a list of runs each with its own pixels: on
/// the board, thousands of small allocations would fill the internal RAM that
/// Slint's own data needs to be fast, while a large one goes to PSRAM.
pub struct AboveLayer {
    /// The pixels of all runs, one run after the other.
    pixels: Vec<Overlay>,
    /// (first column, index of the first pixel in `pixels`) of every run, line
    /// after line. A run ends where the next one's pixels begin.
    runs: Vec<(u16, u32)>,
    /// `runs[lines[y]..lines[y + 1]]` are the runs of line `y`.
    lines: Vec<u32>,
}

impl AboveLayer {
    /// From the layer as rendered into an [`OverlaySheet`] `width` pixels wide.
    pub fn from_pixels(sheet: &[Overlay], width: usize) -> Self {
        let covered = sheet.iter().filter(|p| p.a > 0).count();
        let mut layer = Self {
            pixels: Vec::with_capacity(covered),
            runs: Vec::new(),
            lines: vec![0],
        };
        for line in sheet.chunks_exact(width) {
            let mut x = 0;
            while let Some(skip) = line[x..].iter().position(|p| p.a > 0) {
                let start = x + skip;
                let len = line[start..].iter().position(|p| p.a == 0).unwrap_or(width - start);
                layer.runs.push((start as u16, layer.pixels.len() as u32));
                layer.pixels.extend_from_slice(&line[start..start + len]);
                x = start + len;
            }
            layer.lines.push(layer.runs.len() as u32);
        }
        // The end of the last run.
        layer.runs.push((0, layer.pixels.len() as u32));
        layer.runs.shrink_to_fit();
        layer
    }

    /// Lay columns `x0..x1` of window line `y` over `line`, the whole line.
    pub fn blend_line<P: TargetPixel>(&self, y: usize, x0: usize, x1: usize, line: &mut [P]) {
        self.blend_pixels(y, x0, x1, &mut line[x0..x1]);
    }

    /// Lay columns `x0..x1` of window line `y` over `pixels`, which are those
    /// columns.
    pub fn blend_pixels<P: TargetPixel>(
        &self,
        y: usize,
        x0: usize,
        x1: usize,
        pixels: &mut [P],
    ) {
        let line = pixels;
        for run in self.lines[y] as usize..self.lines[y + 1] as usize {
            let (start, first) = (self.runs[run].0 as usize, self.runs[run].1 as usize);
            let pixels = &self.pixels[first..self.runs[run + 1].1 as usize];
            let from = start.max(x0);
            let to = (start + pixels.len()).min(x1);
            for x in from..to.max(from) {
                let p = pixels[x - start];
                line[x - x0].blend(PremultipliedRgbaColor { red: p.r, green: p.g, blue: p.b, alpha: p.a });
            }
        }
    }
}

/// Where the `above` layer is rendered: a transparent sheet, not the window's
/// black background.
pub struct OverlaySheet<'a> {
    pub pixels: &'a mut [Overlay],
    /// Pixels in a line.
    pub width: usize,
}

impl TargetPixelBuffer for OverlaySheet<'_> {
    type TargetPixel = Overlay;

    fn line_slice(&mut self, line: usize) -> &mut [Overlay] {
        &mut self.pixels[line * self.width..(line + 1) * self.width]
    }

    fn num_lines(&self) -> usize {
        self.pixels.len() / self.width
    }

    fn fill_background(&mut self, _: &slint::Brush, _: &PhysicalRegion) -> bool {
        true // stays transparent
    }
}

/// Where a frame is rendered: the window's pixels in a frame buffer, whose
/// background is not a colour but the `below` layer.
pub struct Frame<'a, P> {
    pub band: &'a mut [P],
    pub below: &'a [P],
    /// Pixels in a line of either.
    pub width: usize,
}

impl<P: TargetPixel + Sync> TargetPixelBuffer for Frame<'_, P> {
    type TargetPixel = P;

    fn line_slice(&mut self, line: usize) -> &mut [P] {
        &mut self.band[line * self.width..(line + 1) * self.width]
    }

    fn num_lines(&self) -> usize {
        self.band.len() / self.width
    }

    fn fill_background(&mut self, _: &slint::Brush, region: &PhysicalRegion) -> bool {
        let (below, width) = (self.below, self.width);
        for_lines_on_both_cores(self.band, width, region, |_, x, w, line, pixels| {
            pixels.copy_from_slice(&below[line * width + x..line * width + x + w]);
        });
        true
    }
}

impl<P: TargetPixel + Sync> Frame<'_, P> {
    /// Lay the `above` layer over the part of the frame that was repainted.
    pub fn blend_above(&mut self, above: &AboveLayer, repainted: &PhysicalRegion) {
        for_lines_on_both_cores(self.band, self.width, repainted, |_, x, w, line, pixels| {
            above.blend_pixels(line, x, x + w, pixels);
        });
    }
}

/// Call `each(worker, x, width, line, pixels)` for every line of every
/// rectangle of `region`, where `pixels` are that line's pixels of `band`
/// (`width` pixels to a line) within the rectangle: the even lines on one core
/// and the odd ones on the other (see `second_core`).
fn for_lines_on_both_cores<P>(
    band: &mut [P],
    width: usize,
    region: &PhysicalRegion,
    each: impl Fn(usize, usize, usize, usize, &mut [P]) + Sync,
) {
    struct Band<P>(*mut P, usize);
    // Safety: see below.
    unsafe impl<P> Sync for Band<P> {}
    let band = Band(band.as_mut_ptr(), band.len());
    let rects: Vec<_> = rects(region).collect();
    crate::second_core::on_both_cores(&|worker| {
        let band = &band;
        for &(x, y, w, h) in &rects {
            for line in (y..y + h).filter(|line| line % 2 == worker) {
                let first = line * width + x;
                assert!(x + w <= width && first + w <= band.1);
                // Safety: within the band (checked), and no two calls get the
                // same pixels: a worker has its own lines, and the rectangles
                // of a region do not overlap.
                let pixels = unsafe { core::slice::from_raw_parts_mut(band.0.add(first), w) };
                each(worker, x, w, line, pixels);
            }
        }
    });
}

/// The rectangles of a dirty region as (x, y, width, height) in window pixels.
pub fn rects(region: &PhysicalRegion) -> impl Iterator<Item = (usize, usize, usize, usize)> + '_ {
    region.iter().map(|(origin, size)| {
        (origin.x as usize, origin.y as usize, size.width as usize, size.height as usize)
    })
}
