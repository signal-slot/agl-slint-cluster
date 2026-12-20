// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Path rendering support for the software renderer using zeno

use super::PhysicalRect;
use super::draw_functions::{LineClip, PremultipliedRgbaColor, TargetPixel, interpolate_color};
use super::{
    AnyGradientCommand, PhysicalLength, PhysicalRegion, RoundedClip, ShapeClip, shape_clips,
};
use alloc::vec;
use alloc::vec::Vec;
use zeno::{Cap, Fill, Join, Mask, Stroke, Style};

pub use zeno::Command;

/// Convert Slint's PathDataIterator to zeno's Command format
pub fn convert_path_data_to_zeno(
    path_data: i_slint_core::graphics::PathDataIterator,
    rotation: crate::RotationInfo,
    scale_factor: i_slint_core::lengths::ScaleFactor,
    offset: euclid::Vector2D<f32, i_slint_core::lengths::PhysicalPx>,
) -> Vec<Command> {
    use crate::Transform as _;
    use i_slint_core::lengths::LogicalPx;
    use lyon_path::Event;
    let mut commands = Vec::new();

    let convert_point = |p| {
        let p = (euclid::Point2D::<f32, LogicalPx>::from_untyped(p) * scale_factor + offset)
            .transformed(rotation);
        zeno::Point::new(p.x, p.y)
    };

    for event in path_data.iter() {
        match event {
            Event::Begin { at } => {
                commands.push(Command::MoveTo(convert_point(at)));
            }
            Event::Line { to, .. } => {
                commands.push(Command::LineTo(convert_point(to)));
            }
            Event::Quadratic { ctrl, to, .. } => {
                commands.push(Command::QuadTo(convert_point(ctrl), convert_point(to)));
            }
            Event::Cubic { ctrl1, ctrl2, to, .. } => {
                commands.push(Command::CurveTo(
                    convert_point(ctrl1),
                    convert_point(ctrl2),
                    convert_point(to),
                ));
            }
            Event::End { close, .. } => {
                if close {
                    commands.push(Command::Close);
                }
            }
        }
    }

    commands
}

/// What a path's coverage mask is filled with.
pub enum Paint {
    Solid(PremultipliedRgbaColor),
    /// Gradient commands, each with the rect it's placed in.
    Gradient(Vec<(PhysicalRect, AnyGradientCommand)>),
}

/// Common rendering logic for both filled and stroked paths.
///
/// Rasterizes the path's mask once and draws it into each rectangle of `region`.
/// `clips` is scratch space for the rounded clips of one rectangle.
fn render_path_with_style<T: TargetPixel>(
    commands: &[Command],
    path_geometry: &PhysicalRect,
    region: &PhysicalRegion,
    rounded_clips: &[RoundedClip],
    clips: &mut Vec<ShapeClip>,
    paint: &Paint,
    style: zeno::Style,
    buffer: &mut impl crate::target_pixel_buffer::TargetPixelBuffer<TargetPixel = T>,
) {
    let path_width = path_geometry.size.width as usize;
    let path_height = path_geometry.size.height as usize;
    if path_width == 0 || path_height == 0 || region.iter_box().next().is_none() {
        return;
    }

    // Only the part of the element the path actually covers is rasterised and
    // scanned: a short arc on a large dial is a small mask, not a dial-sized
    // one. The placement is in whole pixels, so the coverage is the same as
    // that of a mask of the full element.
    let (mask_buffer, placement) = Mask::new(commands).style(style).render();
    if placement.width == 0 || placement.height == 0 {
        return;
    }

    // `region.iter()` and not `iter_box()`: the boxes of a region may overlap,
    // and a path drawn into each of them would be blended twice where they do.
    for clip_geometry in region.iter().map(|(origin, size)| {
        PhysicalRect::new(
            euclid::point2(origin.x as i16, origin.y as i16),
            euclid::size2(size.width as i16, size.height as i16),
        )
    }) {
        clips.clear();
        clips.extend(shape_clips(rounded_clips, &clip_geometry));
        draw_mask(
            &mask_buffer,
            (
                path_geometry.origin.x as isize + placement.left as isize,
                path_geometry.origin.y as isize + placement.top as isize,
                placement.width as usize,
            ),
            &clip_geometry,
            clips,
            paint,
            buffer,
            Rows::All,
        );
    }
}

/// Which lines of the screen a call to [`draw_mask`] draws.
#[derive(Clone, Copy)]
enum Rows {
    All,
    /// Every `WORKERS`-th line, starting with this one: a worker's share.
    Share(usize),
}

impl Rows {
    fn has(self, line: usize) -> bool {
        match self {
            Rows::All => true,
            Rows::Share(worker) => line % crate::parallel::WORKERS == worker,
        }
    }
}

/// A path whose drawing was put off, so that it can be drawn together with
/// the paths that follow it (see [`draw_jobs`]). It has everything that the
/// drawing needs, and nothing that refers to the item it came from.
pub(crate) struct PathJob {
    commands: Vec<Command>,
    style: JobStyle,
    /// Screen position of the path's element.
    origin: (isize, isize),
    /// The pieces of the screen to draw into. They do not overlap.
    clips: Vec<PhysicalRect>,
    paint: Paint,
}

enum JobStyle {
    Fill(Fill),
    Stroke {
        width: f32,
        cap: Cap,
        join: Join,
        miter_limit: f32,
        dash_array: Vec<f32>,
        dash_offset: f32,
    },
}

impl PathJob {
    /// `None` when there is nothing to draw.
    fn new(
        commands: Vec<Command>,
        path_geometry: &PhysicalRect,
        region: &PhysicalRegion,
        paint: Paint,
        style: JobStyle,
    ) -> Option<Self> {
        if path_geometry.size.width <= 0 || path_geometry.size.height <= 0 {
            return None;
        }
        // `region.iter()` and not `iter_box()`: see `render_path_with_style`.
        let clips: Vec<PhysicalRect> = region
            .iter()
            .map(|(origin, size)| {
                PhysicalRect::new(
                    euclid::point2(origin.x as i16, origin.y as i16),
                    euclid::size2(size.width as i16, size.height as i16),
                )
            })
            .collect();
        if clips.is_empty() {
            return None;
        }
        Some(Self {
            commands,
            style,
            origin: (path_geometry.origin.x as isize, path_geometry.origin.y as isize),
            clips,
            paint,
        })
    }

    pub(crate) fn filled(
        commands: Vec<Command>,
        path_geometry: &PhysicalRect,
        region: &PhysicalRegion,
        paint: Paint,
        fill_rule: i_slint_core::items::FillRule,
    ) -> Option<Self> {
        Self::new(commands, path_geometry, region, paint, JobStyle::Fill(zeno_fill(fill_rule)))
    }

    pub(crate) fn stroked(
        commands: Vec<Command>,
        path_geometry: &PhysicalRect,
        region: &PhysicalRegion,
        paint: Paint,
        stroke: StrokeStyle<'_>,
    ) -> Option<Self> {
        let style = JobStyle::Stroke {
            width: stroke.width,
            cap: zeno_cap(stroke.line_cap),
            join: zeno_join(stroke.line_join),
            miter_limit: stroke.miter_limit,
            dash_array: stroke.dash_array.to_vec(),
            dash_offset: stroke.dash_offset,
        };
        Self::new(commands, path_geometry, region, paint, style)
    }

    /// The path's coverage, and where it lies relative to the element.
    fn rasterize(&self) -> (Vec<u8>, zeno::Placement) {
        let style = match &self.style {
            JobStyle::Fill(fill) => Style::Fill(*fill),
            JobStyle::Stroke { width, cap, join, miter_limit, dash_array, dash_offset } => {
                let mut stroke = Stroke::new(*width);
                stroke
                    .cap(*cap)
                    .join(*join)
                    .miter_limit(*miter_limit)
                    .dash(dash_array, *dash_offset);
                Style::Stroke(stroke)
            }
        };
        Mask::new(&self.commands[..]).style(style).render()
    }
}

/// Draw `jobs` into `buffer`, in order, on two cores when the application has
/// provided for that (see [`crate::parallel`]).
///
/// The masks are independent of one another, so the two workers take them from
/// one list as they come. The painting is not -- paths overlap, and are blended
/// over one another in order -- so there each worker paints all of the paths,
/// in order, but only into its own lines of the screen.
#[allow(unsafe_code)]
pub(crate) fn draw_jobs<T: TargetPixel>(
    jobs: &[PathJob],
    buffer: &mut impl crate::target_pixel_buffer::TargetPixelBuffer<TargetPixel = T>,
) {
    use crate::parallel::{Lines, Shared, Slot};
    use core::sync::atomic::{AtomicUsize, Ordering};

    // Safety: the workers only read the jobs. What is not `Sync` in them is
    // the reference-counted list of gradient stops, which they neither clone
    // nor drop.
    let jobs = unsafe { Shared::new(jobs) };

    let masks: Vec<Slot<(Vec<u8>, zeno::Placement)>> =
        jobs.get().iter().map(|_| Slot::empty()).collect();
    let next = AtomicUsize::new(0);
    crate::parallel::run(&|_worker| {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get().get(index) else { break };
            // Safety: `index` was handed out once, so to this worker only.
            unsafe { masks[index].fill(job.rasterize()) };
        }
    });
    let masks: Vec<(Vec<u8>, zeno::Placement)> = masks
        .into_iter()
        .map(|slot| slot.into_inner().expect("every mask was rasterized"))
        .collect();

    // The lines that any of the paths can touch, fetched from the buffer here
    // because the buffer itself cannot be shared.
    let total_lines = buffer.num_lines();
    let all_clips = || jobs.get().iter().flat_map(|job| job.clips.iter());
    let first = all_clips().map(|clip| clip.min_y().max(0) as usize).min().unwrap_or(0);
    let end = all_clips()
        .map(|clip| (clip.max_y().max(0) as usize).min(total_lines))
        .max()
        .unwrap_or(0);
    if first >= end {
        return;
    }
    let lines: Vec<(*mut T, usize)> = (first..end)
        .map(|line| {
            let pixels = buffer.line_slice(line);
            (pixels.as_mut_ptr(), pixels.len())
        })
        .collect();
    // Safety: the pointers stay valid while `buffer` is borrowed, which is
    // until this function returns, and each worker keeps to its own lines
    // (`Rows::Share`).
    let lines = unsafe { Shared::new(lines) };
    let masks = &masks;

    crate::parallel::run(&|worker| {
        // Safety: as above.
        let mut target = unsafe { Lines::new(lines.get(), first, total_lines) };
        for (job, (mask, placement)) in jobs.get().iter().zip(masks) {
            if placement.width == 0 || placement.height == 0 {
                continue;
            }
            for clip in &job.clips {
                draw_mask(
                    mask,
                    (
                        job.origin.0 + placement.left as isize,
                        job.origin.1 + placement.top as isize,
                        placement.width as usize,
                    ),
                    clip,
                    &[],
                    &job.paint,
                    &mut target,
                    Rows::Share(worker),
                );
            }
        }
    });
}

fn zeno_fill(fill_rule: i_slint_core::items::FillRule) -> Fill {
    match fill_rule {
        i_slint_core::items::FillRule::Evenodd => Fill::EvenOdd,
        i_slint_core::items::FillRule::Nonzero | _ => Fill::NonZero,
    }
}

fn zeno_cap(cap: i_slint_core::items::LineCap) -> Cap {
    match cap {
        i_slint_core::items::LineCap::Round => Cap::Round,
        i_slint_core::items::LineCap::Square => Cap::Square,
        i_slint_core::items::LineCap::Butt | _ => Cap::Butt,
    }
}

fn zeno_join(join: i_slint_core::items::LineJoin) -> Join {
    match join {
        i_slint_core::items::LineJoin::Round => Join::Round,
        i_slint_core::items::LineJoin::Bevel => Join::Bevel,
        i_slint_core::items::LineJoin::Miter | _ => Join::Miter,
    }
}

/// Draws `mask` within `clip_geometry`.
/// `mask` is `(x, y, width)`: the screen position of its top left corner and its row length.
fn draw_mask<T: TargetPixel>(
    mask_buffer: &[u8],
    (mask_x_origin, mask_y_origin, mask_width): (isize, isize, usize),
    clip_geometry: &PhysicalRect,
    clips: &[ShapeClip],
    paint: &Paint,
    buffer: &mut impl crate::target_pixel_buffer::TargetPixelBuffer<TargetPixel = T>,
    rows: Rows,
) {
    let mask_height = mask_buffer.len() / mask_width;
    let y_start = (clip_geometry.min_y() as isize).max(mask_y_origin).max(0);
    let y_end = (clip_geometry.max_y() as isize)
        .min(mask_y_origin + mask_height as isize)
        .min(buffer.num_lines() as isize);
    if y_start >= y_end {
        return;
    }
    let x_start = (clip_geometry.min_x() as isize).max(mask_x_origin).max(0);
    let x_end = (clip_geometry.max_x() as isize)
        .min(mask_x_origin + mask_width as isize)
        .min(buffer.line_slice(y_start as usize).len() as isize);
    if x_start >= x_end {
        return;
    }
    let mask_x = (x_start - mask_x_origin) as usize;
    let (x_start, x_end, y_start, y_end) =
        (x_start as usize, x_end as usize, y_start as usize, y_end as usize);
    // A row's mask scaled by the rounded clips, for the rows that cross one of their corners.
    let mut clipped_row = vec![0u8; if clips.is_empty() { 0 } else { x_end - x_start }];

    for screen_y in y_start..y_end {
        if !rows.has(screen_y) {
            continue;
        }
        let row_start = (screen_y as isize - mask_y_origin) as usize * mask_width + mask_x;
        let mut mask_row = &mask_buffer[row_start..row_start + (x_end - x_start)];
        if let Some(line_clip) = LineClip::new(
            clip_geometry,
            PhysicalLength::new(screen_y as i16),
            clips,
            x_end - x_start,
            (x_start as isize - clip_geometry.min_x() as isize) as i16,
            (clip_geometry.max_x() as isize - x_end as isize) as i16,
        ) {
            clipped_row.fill(0);
            let inner = line_clip.inner.clone();
            clipped_row[inner.clone()].copy_from_slice(&mask_row[inner]);
            line_clip.for_each_edge_chunk(|chunk, coverage| {
                for (x, c) in chunk.zip(coverage) {
                    clipped_row[x] = (mask_row[x] as u16 * *c as u16 / 255) as u8;
                }
            });
            mask_row = &clipped_row;
        }
        let line = buffer.line_slice(screen_y);

        match paint {
            Paint::Solid(color) => {
                let line = &mut line[x_start..x_end];
                let mut next = 0;
                while let Some(start) = next_covered(mask_row, next) {
                    let end = mask_row[start..]
                        .iter()
                        .position(|&c| c == 0)
                        .map_or(mask_row.len(), |len| start + len);
                    for (pixel, &coverage) in line[start..end].iter_mut().zip(&mask_row[start..end])
                    {
                        // Scale all color components by coverage to maintain premultiplication
                        let coverage = coverage as u16;
                        let alpha_color = PremultipliedRgbaColor {
                            red: ((color.red as u16 * coverage) / 255) as u8,
                            green: ((color.green as u16 * coverage) / 255) as u8,
                            blue: ((color.blue as u16 * coverage) / 255) as u8,
                            alpha: ((color.alpha as u16 * coverage) / 255) as u8,
                        };
                        T::blend(pixel, alpha_color);
                    }
                    next = end;
                }
            }
            Paint::Gradient(gradients) => {
                let line_number = PhysicalLength::new(screen_y as i16);
                let mut run_end = 0;
                while let Some(run_start) = next_covered(mask_row, run_end) {
                    let opaque = mask_row[run_start] == u8::MAX;
                    run_end = mask_row[run_start..]
                        .iter()
                        .position(|&c| c == 0 || (c == u8::MAX) != opaque)
                        .map_or(mask_row.len(), |len| run_start + len);
                    let run = x_start + run_start..x_start + run_end;
                    if opaque {
                        for (rect, gradient) in gradients {
                            gradient.as_command::<T>().draw_line(
                                rect,
                                line_number,
                                &mut line[run.clone()],
                                run.start as i16 - rect.min_x(),
                                rect.max_x() - run.end as i16,
                            );
                        }
                        continue;
                    }
                    blend_with_coverage(
                        line,
                        run,
                        |scratch, chunk| {
                            for (rect, gradient) in gradients {
                                gradient.as_command::<T>().draw_scratch_line(
                                    rect,
                                    line_number,
                                    scratch,
                                    chunk.start as i16 - rect.min_x(),
                                    rect.max_x() - chunk.end as i16,
                                );
                            }
                        },
                        |x| mask_row[x - x_start] as u32,
                    );
                }
            }
        }
    }
}

/// The index of the first covered (non-zero) pixel of `mask_row` at or after `from`.
///
/// Most of a stroke's mask is empty -- an arc is a thin line in a large
/// bounding box -- so the empty stretches are skipped a word at a time.
fn next_covered(mask_row: &[u8], from: usize) -> Option<usize> {
    let rest = mask_row.get(from..)?;
    let (head, words, tail) = bytemuck::pod_align_to::<u8, u32>(rest);
    if let Some(i) = head.iter().position(|&c| c != 0) {
        return Some(from + i);
    }
    let empty_words = words.iter().position(|&w| w != 0).unwrap_or(words.len());
    let skipped = head.len() + empty_words * 4;
    let _ = tail;
    rest[skipped..].iter().position(|&c| c != 0).map(|i| from + skipped + i)
}

/// `coverage(x)` is 0 to 255.
/// `draw` draws the gradient for a sub-range of `range` into a cleared scratch buffer.
fn blend_with_coverage<T: TargetPixel>(
    buffer: &mut [T],
    range: core::ops::Range<usize>,
    mut draw: impl FnMut(&mut [PremultipliedRgbaColor], core::ops::Range<usize>),
    coverage: impl Fn(usize) -> u32,
) {
    // Bounds the stack scratch buffer.
    const CHUNK: usize = 16;
    let mut scratch = [PremultipliedRgbaColor::default(); CHUNK];
    for start in range.clone().step_by(CHUNK) {
        let chunk = start..(start + CHUNK).min(range.end);
        let scratch = &mut scratch[..chunk.len()];
        scratch.fill(PremultipliedRgbaColor::default());
        draw(scratch, chunk.clone());
        for (x, color) in chunk.zip(scratch.iter()) {
            let color = interpolate_color(coverage(x), PremultipliedRgbaColor::default(), *color);
            buffer[x].blend(color);
        }
    }
}

/// Render a filled path
///
/// * `commands` - The path commands to render
/// * `path_geometry` - The full bounding box of the path in screen coordinates
/// * `region` - Where the path should be rendered (intersection of path, clip and dirty region)
/// * `rounded_clips` - The rounded clips the path is drawn in
/// * `clips` - Scratch space for the rounded clips of one rectangle of `region`
/// * `paint` - What to fill the path's coverage with
/// * `fill_rule` - How overlapping and nested contours determine the inside of the path
/// * `buffer` - The target pixel buffer
pub fn render_filled_path<T: TargetPixel>(
    commands: &[Command],
    path_geometry: &PhysicalRect,
    region: &PhysicalRegion,
    rounded_clips: &[RoundedClip],
    clips: &mut Vec<ShapeClip>,
    paint: &Paint,
    fill_rule: i_slint_core::items::FillRule,
    buffer: &mut impl crate::target_pixel_buffer::TargetPixelBuffer<TargetPixel = T>,
) {
    let fill = match fill_rule {
        i_slint_core::items::FillRule::Evenodd => Fill::EvenOdd,
        i_slint_core::items::FillRule::Nonzero | _ => Fill::NonZero,
    };
    render_path_with_style(
        commands,
        path_geometry,
        region,
        rounded_clips,
        clips,
        paint,
        zeno::Style::Fill(fill),
        buffer,
    );
}

#[derive(Clone, Copy)]
pub struct StrokeStyle<'a> {
    pub width: f32,
    pub line_cap: i_slint_core::items::LineCap,
    pub line_join: i_slint_core::items::LineJoin,
    pub miter_limit: f32,
    pub dash_array: &'a [f32],
    pub dash_offset: f32,
}

/// Render a stroked path
///
/// * `commands` - The path commands to render
/// * `path_geometry` - The full bounding box of the path in screen coordinates
/// * `region` - Where the path should be rendered (intersection of path, clip and dirty region)
/// * `rounded_clips` - The rounded clips the path is drawn in
/// * `clips` - Scratch space for the rounded clips of one rectangle of `region`
/// * `paint` - What to fill the path's coverage with
/// * `stroke_width` - The width of the stroke
/// * `buffer` - The target pixel buffer
pub fn render_stroked_path<T: TargetPixel>(
    commands: &[Command],
    path_geometry: &PhysicalRect,
    region: &PhysicalRegion,
    rounded_clips: &[RoundedClip],
    clips: &mut Vec<ShapeClip>,
    paint: &Paint,
    stroke_style: StrokeStyle<'_>,
    buffer: &mut impl crate::target_pixel_buffer::TargetPixelBuffer<TargetPixel = T>,
) {
    let mut stroke = Stroke::new(stroke_style.width);
    stroke
        .cap(match stroke_style.line_cap {
            i_slint_core::items::LineCap::Round => Cap::Round,
            i_slint_core::items::LineCap::Square => Cap::Square,
            i_slint_core::items::LineCap::Butt | _ => Cap::Butt,
        })
        .join(match stroke_style.line_join {
            i_slint_core::items::LineJoin::Round => Join::Round,
            i_slint_core::items::LineJoin::Bevel => Join::Bevel,
            i_slint_core::items::LineJoin::Miter | _ => Join::Miter,
        })
        .miter_limit(stroke_style.miter_limit)
        .dash(stroke_style.dash_array, stroke_style.dash_offset);

    let style = Style::Stroke(stroke);
    render_path_with_style(
        commands,
        path_geometry,
        region,
        rounded_clips,
        clips,
        paint,
        style,
        buffer,
    );
}
