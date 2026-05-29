//! Programmatic logo / window-icon generation.
//!
//! `phone()` is the primary mark: an iPhone-style body with a dense treemap
//! screen. `variant()` keeps the earlier A/B/C concepts for reference.

use image::{Rgba, RgbaImage};

const BG: [u8; 4] = [24, 26, 32, 255];
const BLUE: [u8; 4] = [86, 156, 214, 255];
const TEAL: [u8; 4] = [78, 201, 176, 255];
const GREEN: [u8; 4] = [140, 190, 100, 255];
const AMBER: [u8; 4] = [224, 174, 94, 255];
const PURPLE: [u8; 4] = [197, 134, 192, 255];
const RED: [u8; 4] = [224, 108, 108, 255];
const GRAY: [u8; 4] = [150, 158, 168, 255];
const LENS: [u8; 4] = [240, 240, 245, 255];

const TILES: [[u8; 4]; 7] = [BLUE, TEAL, GREEN, AMBER, PURPLE, RED, GRAY];

fn fill(img: &mut RgbaImage, x: i64, y: i64, w: i64, h: i64, c: [u8; 4]) {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    for yy in y.max(0)..(y + h).min(ih) {
        for xx in x.max(0)..(x + w).min(iw) {
            img.put_pixel(xx as u32, yy as u32, Rgba(c));
        }
    }
}

fn ring(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, thick: f32, c: [u8; 4]) {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let r_in = (r - thick).max(0.0);
    for yy in 0..ih {
        for xx in 0..iw {
            let dx = xx as f32 + 0.5 - cx;
            let dy = yy as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= r && d >= r_in {
                img.put_pixel(xx as u32, yy as u32, Rgba(c));
            }
        }
    }
}

fn thick_line(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, c: [u8; 4]) {
    let steps = ((x1 - x0).hypot(y1 - y0).ceil() as i64).max(1);
    let half = (t / 2.0).round() as i64;
    for s in 0..=steps {
        let f = s as f32 / steps as f32;
        let px = (x0 + (x1 - x0) * f).round() as i64;
        let py = (y0 + (y1 - y0) * f).round() as i64;
        fill(img, px - half, py - half, half * 2, half * 2, c);
    }
}

fn corner_clipped(xx: i64, yy: i64, x: i64, y: i64, w: i64, h: i64, r: i64) -> bool {
    if r <= 0 {
        return false;
    }
    let r2 = (r * r) as f32;
    let test = |cx: i64, cy: i64| {
        let dx = xx as f32 + 0.5 - cx as f32;
        let dy = yy as f32 + 0.5 - cy as f32;
        dx * dx + dy * dy > r2
    };
    if xx < x + r && yy < y + r {
        test(x + r, y + r)
    } else if xx >= x + w - r && yy < y + r {
        test(x + w - r, y + r)
    } else if xx < x + r && yy >= y + h - r {
        test(x + r, y + h - r)
    } else if xx >= x + w - r && yy >= y + h - r {
        test(x + w - r, y + h - r)
    } else {
        false
    }
}

fn rounded_rect(img: &mut RgbaImage, x: i64, y: i64, w: i64, h: i64, r: i64, c: [u8; 4]) {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    for yy in y.max(0)..(y + h).min(ih) {
        for xx in x.max(0)..(x + w).min(iw) {
            if !corner_clipped(xx, yy, x, y, w, h, r) {
                img.put_pixel(xx as u32, yy as u32, Rgba(c));
            }
        }
    }
}

fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 33
}

/// Recursively split a rect into a dense, varied treemap of colored tiles.
fn treemap_fill(img: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32, depth: u32, rng: &mut u64) {
    let leaf = w < 7.0 || h < 7.0 || depth >= 7 || (depth >= 2 && lcg(rng).is_multiple_of(4));
    if leaf {
        let c = TILES[(lcg(rng) % TILES.len() as u64) as usize];
        let gap = 1.0_f32;
        fill(
            img,
            x.round() as i64,
            y.round() as i64,
            (w - gap).max(1.0) as i64,
            (h - gap).max(1.0) as i64,
            c,
        );
        return;
    }
    let ratio = 0.36 + (lcg(rng) % 1000) as f32 / 1000.0 * 0.28;
    if w >= h {
        let lw = w * ratio;
        treemap_fill(img, x, y, lw, h, depth + 1, rng);
        treemap_fill(img, x + lw, y, w - lw, h, depth + 1, rng);
    } else {
        let lh = h * ratio;
        treemap_fill(img, x, y, w, lh, depth + 1, rng);
        treemap_fill(img, x, y + lh, w, h - lh, depth + 1, rng);
    }
}

/// Primary logo: phone body + dense treemap screen.
pub fn phone(size: u32) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(size, size, Rgba(BG));
    let s = size as f32;
    let isz = size as i64;

    let pw = (s * 0.54) as i64;
    let ph = (s * 0.9) as i64;
    let px = (isz - pw) / 2;
    let py = (isz - ph) / 2;
    let r = (s * 0.13) as i64;
    rounded_rect(&mut img, px, py, pw, ph, r, [12, 13, 16, 255]); // body

    let b = (s * 0.035).round() as i64; // bezel
    let top = (s * 0.06) as i64;
    let sx = px + b;
    let sy = py + top;
    let sw = pw - 2 * b;
    let sh = ph - 2 * top;
    let sr = (r - b).max(0);
    rounded_rect(&mut img, sx, sy, sw, sh, sr, [16, 18, 23, 255]); // screen

    // dynamic island
    let iw = (sw as f32 * 0.36) as i64;
    let ih = (s * 0.028).max(3.0) as i64;
    let ix = sx + (sw - iw) / 2;
    let iy = sy + (s * 0.018) as i64;
    rounded_rect(&mut img, ix, iy, iw, ih, ih / 2, [0, 0, 0, 255]);

    // dense treemap fill below the island
    let m = (s * 0.012) as i64;
    let tx = sx + m;
    let ty = iy + ih + m;
    let tw = sw - 2 * m;
    let bottom_pad = (s * 0.03) as i64;
    let th = (sy + sh) - ty - bottom_pad;
    let mut rng: u64 = 0x5132_7af3_9c01;
    treemap_fill(&mut img, tx as f32, ty as f32, tw as f32, th as f32, 0, &mut rng);

    // home indicator
    let hw = (sw as f32 * 0.32) as i64;
    let hh = (s * 0.013).max(1.0) as i64;
    let hx = sx + (sw - hw) / 2;
    let hy = sy + sh - (s * 0.028) as i64;
    rounded_rect(&mut img, hx, hy, hw, hh, hh / 2, [70, 74, 84, 255]);

    img
}

/// Earlier concepts: 0 = treemap+magnifier, 1 = concentric squares, 2 = bars.
pub fn variant(v: u8, size: u32) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(size, size, Rgba(BG));
    let s = size as f32;
    let m = (s / 8.0) as i64;
    let inner = size as i64 - 2 * m;
    let g = ((s / 40.0) as i64).max(1);

    match v {
        0 => {
            let left_w = (inner as f32 * 0.55) as i64;
            let right_x = m + left_w + g;
            let right_w = (size as i64 - m) - right_x;
            fill(&mut img, m, m, left_w, inner, BLUE);
            let top_h = (inner as f32 * 0.5) as i64;
            fill(&mut img, right_x, m, right_w, top_h, TEAL);
            let bot_y = m + top_h + g;
            let bot_h = inner - top_h - g;
            let half_w = (right_w - g) / 2;
            fill(&mut img, right_x, bot_y, half_w, bot_h, GREEN);
            fill(&mut img, right_x + half_w + g, bot_y, right_w - half_w - g, bot_h, AMBER);
            let cx = s * 0.60;
            let cy = s * 0.58;
            let rr = s * 0.20;
            ring(&mut img, cx, cy, rr, s * 0.055, LENS);
            thick_line(&mut img, cx + rr * 0.7, cy + rr * 0.7, s * 0.84, s * 0.84, s * 0.07, LENS);
        }
        1 => {
            let colors = [BLUE, TEAL, GREEN, AMBER];
            let step = inner / 8;
            for (i, c) in colors.iter().enumerate() {
                let off = m + step * i as i64;
                let sz = inner - 2 * step * i as i64;
                if sz <= 0 {
                    break;
                }
                fill(&mut img, off, off, sz, sz, *c);
            }
        }
        _ => {
            let colors = [BLUE, TEAL, GREEN, AMBER];
            let bar_h = (inner - 3 * g) / 4;
            for (i, c) in colors.iter().enumerate() {
                let y = m + (bar_h + g) * i as i64;
                let w = inner - (inner / 5) * i as i64;
                fill(&mut img, m, y, w, bar_h, *c);
            }
        }
    }
    img
}
