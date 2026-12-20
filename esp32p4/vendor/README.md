# Vendored Slint crates

`i-slint-renderer-software/` and `i-slint-core/` are the crates of those names,
version 1.19.1, as published on crates.io, with the changes in
`i-slint-renderer-software.patch` and `i-slint-core.patch` (`parallel.rs` is a
new file). `../Cargo.toml`
patches them into the build.

Slint's software renderer repaints the part of the window that changed. On
this board the cost of a frame is, nearly enough, what it repaints, and
upstream repaints far more than changed whenever a `Path` moves. The changes:

1. **A `Path` is rasterised over the area it covers**
   (`i-slint-renderer-software/path.rs`). Upstream builds and scans a mask the
   size of the whole element: a dial arc sweeping 40 degrees costs as much as a
   full circle.
2. **A `Path` reports the rectangle it covers as its bounding rectangle**
   (`i-slint-core/items/path.rs`). Upstream reports the element, so an arc that
   advances by a pixel marks the whole dial as changed.
3. **A dirty region holds eight rectangles instead of three, and merges the
   two that waste the least when it is full** (`i-slint-core/partial_renderer.rs`,
   `i-slint-renderer-software/api.rs`). Upstream merges each further rectangle
   into one of the first three: with a dial on either side of the window and a
   number between them, one rectangle soon spans the window.
4. **A path is drawn into the non-overlapping pieces of the dirty region**
   (`i-slint-renderer-software/path.rs`). Upstream draws it into each of the
   region's rectangles, which may overlap, and it is then blended twice where
   they do. Change 3 makes overlaps common; with three rectangles it is rare.

5. **Empty stretches of a path's mask are skipped a word at a time, and a
   `Path` remembers its bounding rectangle** (`i-slint-renderer-software/path.rs`,
   `i-slint-core/items/path.rs`). Small change, small gain (about 5%): an arc's
   mask is mostly empty, and change 2 is asked for on every frame, for every
   `Path`.

6. **Paths that follow one another are drawn together, on two CPU cores**
   (`i-slint-renderer-software/parallel.rs`, `path.rs`, `lib.rs`, and
   `set_parallel_runner` in `api.rs`). A path is put off until something that
   is not a path wants to draw, or the frame ends. The batch's masks are then
   rasterised by two workers taking them from one list, and painted by two
   workers that each paint every path, in order, into every other line of the
   screen -- so the order in which overlapping paths are blended stays what it
   was. The renderer has no threads: the application provides the second one
   (`../src/second_core.rs`), and without it the two halves run one after the
   other. Only rasterising and painting run there; nothing of Slint's state is
   touched off the rendering thread.

Together with the layers of `../src/main.rs`, they took a frame from 100 ms to
between 18 and 26 ms. `../check/` compares the result with a single-pass
rendering, frame by frame; run it after touching any of this.

Both crates keep Slint's licence (`LICENSES/` in each, and the header of every
file): GPL-3.0-only, or Slint's royalty-free or commercial licences. They are
not under this repository's MIT licence.

To move to another Slint version: copy the new crates from
`~/.cargo/registry/src/*/<name>-<version>/` over the two directories, apply the
patches (`patch -p1` inside each), change the version in `../Cargo.toml` and
`../check/Cargo.toml`, and run `../check/run.sh`. Whatever of this is accepted
upstream can be dropped from the patches; with all of it upstream, delete this
directory and the `[patch]` sections.
