//! Out-of-band oracle. Enumerate pixel centres in each capsule's bounding box,
//! not the production block/band compositor. A bit per pixel avoids carrying a
//! second 24 MP composite through the timed interval.

use mosaic_core::{
    image_loader::SourceImage,
    mosaic_types::{MosaicOp, SourcePoint},
    pdf::scale_op_to_render_space,
};

use super::{Layout, Position};

pub(super) struct Witness {
    offset: usize,
    bgra: [u8; 4],
}

impl Witness {
    pub(super) fn matches(&self, image: &[u8]) -> bool {
        image.get(self.offset..self.offset + 4) == Some(self.bgra.as_slice())
    }
}

pub(super) struct Reference {
    pub ops: Vec<MosaicOp>,
    pub witnesses: Vec<Option<Witness>>,
    covered: Vec<u64>,
    block: usize,
}

impl Reference {
    pub(super) fn new(
        layout: &Layout,
        source: &SourceImage,
        warmup: &[Position],
        measured: &[Position],
    ) -> Self {
        let pixels = source.rgba.len() / 4;
        let mut reference = Self {
            ops: Vec::new(),
            witnesses: Vec::with_capacity(measured.len()),
            covered: vec![0; pixels.div_ceil(64)],
            block: 23,
        };
        for positions in [warmup, measured] {
            if positions.is_empty() {
                continue;
            }
            let op = MosaicOp::Stroke {
                points: positions.iter().map(|&p| layout.canonical(p)).collect(),
                radius: 47.,
                block_size: 23,
            };
            let render = scale_op_to_render_space(
                &op,
                layout.view.image_width,
                layout.view.image_height,
                source.width,
                source.height,
            );
            reference.ops.push(op);
            reference.witnesses.clear();
            let MosaicOp::Stroke {
                points,
                radius,
                block_size,
            } = render
            else {
                unreachable!()
            };
            reference.block = block_size as usize;
            let mut from = points[0];
            for to in points {
                let fresh = reference.cover(source, from, to, f64::from(radius));
                let witness = fresh.map(|(x, y)| {
                    let w = source.width as usize;
                    let h = source.height as usize;
                    let offset = match layout.view.rotation_quarter_turns {
                        0 => y * w + x,
                        1 => x * h + h - 1 - y,
                        2 => (h - 1 - y) * w + w - 1 - x,
                        _ => (w - 1 - x) * h + y,
                    } * 4;
                    let mut bgra = mean(source, x, y, reference.block);
                    bgra.swap(0, 2);
                    Witness { offset, bgra }
                });
                reference.witnesses.push(witness);
                from = to;
            }
        }
        reference
    }

    // Classify by geometry, independently of whether old and new colors match.
    fn cover(
        &mut self,
        source: &SourceImage,
        a: SourcePoint,
        b: SourcePoint,
        r: f64,
    ) -> Option<(usize, usize)> {
        let (ax, ay) = (f64::from(a.x), f64::from(a.y));
        let (bx, by) = (f64::from(b.x), f64::from(b.y));
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let width = source.width as usize;
        let right = ((ax.max(bx) + r).ceil() as usize).min(width);
        let bottom = ((ay.max(by) + r).ceil() as usize).min(source.height as usize);
        let mut witness = None;
        for y in (ay.min(by) - r) as usize..bottom {
            for x in (ax.min(bx) - r) as usize..right {
                let index = y * width + x;
                let word = &mut self.covered[index / 64];
                let bit = 1 << (index % 64);
                if *word & bit != 0 {
                    continue;
                }
                let (px, py) = (x as f64 + 0.5 - ax, y as f64 + 0.5 - ay);
                let t = if len2 > 0. {
                    ((px * dx + py * dy) / len2).clamp(0., 1.)
                } else {
                    0.
                };
                if (px - t * dx).powi(2) + (py - t * dy).powi(2) <= r * r {
                    *word |= bit;
                    witness.get_or_insert((x, y));
                }
            }
        }
        witness
    }

    pub(super) fn pixels_match(&self, source: &SourceImage, actual: &[u8]) -> bool {
        if source.rgba.len() != actual.len() {
            return false;
        }
        let w = source.width as usize;
        let mut cached = None;
        for (i, (&bits, chunk)) in self.covered.iter().zip(actual.chunks(256)).enumerate() {
            let start = i * 256;
            let original = &source.rgba[start..start + chunk.len()];
            if bits == 0 {
                if chunk != original {
                    return false;
                }
                continue;
            }
            for (j, pixel) in chunk.as_chunks::<4>().0.iter().enumerate() {
                if bits & (1 << j) == 0 {
                    if pixel != &original[j * 4..j * 4 + 4] {
                        return false;
                    }
                } else {
                    let index = i * 64 + j;
                    let (x, y) = (index % w, index / w);
                    let cell = (x / self.block, y / self.block);
                    let color = match cached {
                        Some((key, color)) if key == cell => color,
                        _ => mean(source, x, y, self.block),
                    };
                    cached = Some((cell, color));
                    if *pixel != color {
                        return false;
                    }
                }
            }
        }
        true
    }
}

fn mean(source: &SourceImage, x: usize, y: usize, block: usize) -> [u8; 4] {
    let (w, h) = (source.width as usize, source.height as usize);
    let (left, top) = (x / block * block, y / block * block);
    let mut sum = [0u32; 4];
    let mut count = 0;
    for y in top..(top + block).min(h) {
        for x in left..(left + block).min(w) {
            let i = (y * w + x) * 4;
            for (total, value) in sum.iter_mut().zip(&source.rgba[i..i + 4]) {
                *total += u32::from(*value);
            }
            count += 1;
        }
    }
    sum.map(|v| ((v + count / 2) / count) as u8)
}
