//! Seismo's icon, drawn in code so it is sharp at every size Windows asks for: a graphite
//! square with rounded corners, a paper-coloured seismic trace, and a red pen dot.

/// Graphite, paper and red ink from the theme.
const GRAPHITE: [f32; 3] = [0x24 as f32, 0x23 as f32, 0x1f as f32];
const PAPER: [f32; 3] = [0xf1 as f32, 0xef as f32, 0xe9 as f32];
const RED: [f32; 3] = [0xff as f32, 0x6b as f32, 0x7c as f32];

/// The trace, in a 0-to-1 box: flat, a small tremor, the big spike, and back to flat.
const TRACE: [(f32, f32); 9] = [
    (0.15, 0.57),
    (0.30, 0.57),
    (0.37, 0.47),
    (0.44, 0.66),
    (0.52, 0.22),
    (0.60, 0.78),
    (0.67, 0.46),
    (0.73, 0.57),
    (0.80, 0.57),
];
const DOT: (f32, f32) = (0.80, 0.57);

/// `size` x `size` RGBA pixels with straight (not premultiplied) alpha.
pub fn draw(size: u32) -> Vec<u8> {
    let n = size.max(1) as usize;
    let s = n as f32;
    // Lines at least about 1.6 px wide, so the trace survives at 16 px.
    let half_width = (0.045f32).max(0.8 / s);
    let dot_radius = (0.085f32).max(1.4 / s);
    const GRID: usize = 4;
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            let mut sum = [0f32; 3];
            let mut inside = 0u32;
            for sy in 0..GRID {
                for sx in 0..GRID {
                    let x = (px as f32 + (sx as f32 + 0.5) / GRID as f32) / s;
                    let y = (py as f32 + (sy as f32 + 0.5) / GRID as f32) / s;
                    if !in_rounded_square(x, y) {
                        continue;
                    }
                    inside += 1;
                    let colour = if distance(x, y, DOT.0, DOT.1) <= dot_radius {
                        RED
                    } else if distance_to_trace(x, y) <= half_width {
                        PAPER
                    } else {
                        GRAPHITE
                    };
                    for k in 0..3 {
                        sum[k] += colour[k];
                    }
                }
            }
            let at = (py * n + px) * 4;
            if inside > 0 {
                for k in 0..3 {
                    out[at + k] = (sum[k] / inside as f32).round() as u8;
                }
                out[at + 3] = (inside as f32 / (GRID * GRID) as f32 * 255.0).round() as u8;
            }
        }
    }
    out
}

/// The icon as a Slint image, for the window's title bar and the taskbar.
pub fn image(size: u32) -> slint::Image {
    let pixels = draw(size);
    let buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, size, size);
    slint::Image::from_rgba8(buffer)
}

fn in_rounded_square(x: f32, y: f32) -> bool {
    const INSET: f32 = 0.03;
    const RADIUS: f32 = 0.2;
    let (lo, hi) = (INSET + RADIUS, 1.0 - INSET - RADIUS);
    let cx = x.clamp(lo, hi);
    let cy = y.clamp(lo, hi);
    distance(x, y, cx, cy) <= RADIUS
}

fn distance(x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    ((x0 - x1).powi(2) + (y0 - y1).powi(2)).sqrt()
}

fn distance_to_trace(x: f32, y: f32) -> f32 {
    TRACE
        .windows(2)
        .map(|w| distance_to_segment(x, y, w[0], w[1]))
        .fold(f32::MAX, f32::min)
}

fn distance_to_segment(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    distance(x, y, a.0 + t * dx, a.1 + t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(p: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * size + x) * 4) as usize;
        [p[at], p[at + 1], p[at + 2], p[at + 3]]
    }

    #[test]
    fn corners_are_clear_and_the_middle_is_drawn() {
        for size in [16, 20, 24, 32, 64] {
            let p = draw(size);
            assert_eq!(p.len(), (size * size * 4) as usize);
            assert_eq!(pixel(&p, size, 0, 0)[3], 0, "{size}: corner");
            assert_eq!(
                pixel(&p, size, size / 2, size - 3)[3],
                255,
                "{size}: inside"
            );
        }
    }

    #[test]
    fn the_trace_and_the_dot_show() {
        let size = 64;
        let p = draw(size);
        // The pen dot is red ink.
        let dot = pixel(&p, size, (DOT.0 * 64.0) as u32, (DOT.1 * 64.0) as u32);
        assert!(dot[0] > 200 && dot[1] < 140, "{dot:?}");
        // The flat start of the trace is paper.
        let trace = pixel(&p, size, (0.22 * 64.0) as u32, (0.57 * 64.0) as u32);
        assert!(trace[0] > 200 && trace[1] > 200, "{trace:?}");
        // Above it is graphite.
        let ground = pixel(&p, size, (0.22 * 64.0) as u32, (0.30 * 64.0) as u32);
        assert!(ground[0] < 60, "{ground:?}");
    }
}
