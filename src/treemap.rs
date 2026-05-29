//! Squarified treemap layout + egui rendering.

use crate::diff::DiffNode;
use crate::model::Node;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Rounding, Stroke};

const MIN_SIZE: f32 = 3.0;

pub struct Hover {
    pub name: String,
    pub path: String,
    pub compressed: u64,
    pub uncompressed: u64,
    pub is_dir: bool,
    pub parts: Vec<crate::model::AssetPart>,
}

pub fn human(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// Role/extension based color (theme-independent mid-tones).
pub fn color_for_ext(ext: &str) -> Color32 {
    match ext {
        "uexp" => Color32::from_rgb(86, 156, 214),
        "ubulk" | "uptnl" => Color32::from_rgb(78, 201, 176),
        "uasset" | "umap" => Color32::from_rgb(140, 190, 100),
        "ushaderbytecode" => Color32::from_rgb(197, 134, 192),
        "mp4" | "bk2" | "webm" => Color32::from_rgb(224, 108, 108),
        "wem" | "bnk" | "ogg" | "wav" => Color32::from_rgb(224, 174, 94),
        "bin" => Color32::from_rgb(160, 160, 160),
        "ini" | "json" | "uplugin" | "uproject" | "txt" => Color32::from_rgb(130, 130, 180),
        _ => Color32::from_rgb(140, 150, 160),
    }
}

/// Role/extension based color for a file leaf, derived from its name.
pub fn color_for(name: &str) -> Color32 {
    color_for_ext(&name.rsplit('.').next().unwrap_or("").to_lowercase())
}

/// Color for a node: grouped assets use their largest part's role.
fn node_color(node: &Node) -> Color32 {
    match node.parts.first() {
        Some(p) => color_for_ext(&p.ext),
        None => color_for(&node.name),
    }
}

fn matches_search(name: &str, search: &str) -> bool {
    if search.is_empty() {
        return true;
    }
    let lname = name.to_lowercase();
    // The query is already lowercased by the caller. Split it on separators and require
    // each token as a substring, so "textur_" or "texture array" still match
    // "texture_array" (a stray separator no longer breaks the match).
    search
        .split(['_', ' ', '/', '.', '-'])
        .filter(|t| !t.is_empty())
        .all(|t| lname.contains(t))
}

/// Build the set of node identities (by address) that match the search — a folder "matches"
/// if any descendant does. Precomputed once per frame so `draw` is O(1) per node instead of
/// re-walking each subtree.
pub fn collect_matches(node: &Node, search: &str, set: &mut std::collections::HashSet<usize>) -> bool {
    let hit = if node.is_dir {
        let mut any = false;
        for c in &node.children {
            if collect_matches(c, search, set) {
                any = true;
            }
        }
        any
    } else {
        matches_search(&node.name, search)
    };
    if hit {
        set.insert(node as *const Node as usize);
    }
    hit
}

fn dim_if(base: Color32, matched: bool) -> Color32 {
    if matched {
        base
    } else {
        base.gamma_multiply(0.26)
    }
}

/// Legend entries (label, color) matching `color_for`.
pub fn legend() -> [(&'static str, Color32); 9] {
    [
        ("uexp", Color32::from_rgb(86, 156, 214)),
        ("ubulk", Color32::from_rgb(78, 201, 176)),
        ("uasset/umap", Color32::from_rgb(140, 190, 100)),
        ("shader", Color32::from_rgb(197, 134, 192)),
        ("video", Color32::from_rgb(224, 108, 108)),
        ("audio", Color32::from_rgb(224, 174, 94)),
        ("data", Color32::from_rgb(160, 160, 160)),
        ("config", Color32::from_rgb(130, 130, 180)),
        ("other", Color32::from_rgb(140, 150, 160)),
    ]
}

fn folder_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(28, 31, 38)
    } else {
        Color32::from_rgb(231, 233, 237)
    }
}

fn folder_border(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(64, 70, 82)
    } else {
        Color32::from_rgb(168, 173, 183)
    }
}

/// Color for a directory rendered as a single cell (depth-limited).
fn folder_cell(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(48, 52, 60)
    } else {
        Color32::from_rgb(205, 208, 215)
    }
}

/// Pick a readable text color for a given background luminance.
fn text_color_for(bg: Color32) -> Color32 {
    let l = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if l > 150.0 {
        Color32::from_rgb(15, 17, 20)
    } else {
        Color32::from_rgb(236, 236, 236)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    painter: &egui::Painter,
    node: &Node,
    rect: Rect,
    depth: usize,
    max_depth: usize,
    path: &str,
    pointer: Option<Pos2>,
    font_size: f32,
    dark: bool,
    matches: Option<&std::collections::HashSet<usize>>,
    hover: &mut Option<Hover>,
    trail: &mut Vec<usize>,
    picked: &mut Option<Vec<usize>>,
) {
    let matched = matches.is_none_or(|s| s.contains(&(node as *const Node as usize)));
    let base_color = if node.is_dir { folder_cell(dark) } else { node_color(node) };

    if rect.width() < MIN_SIZE || rect.height() < MIN_SIZE {
        painter.rect_filled(rect, Rounding::ZERO, dim_if(base_color, matched));
        return;
    }

    if pointer.is_some_and(|p| rect.contains(p)) {
        *hover = Some(Hover {
            name: node.name.clone(),
            path: path.to_string(),
            compressed: node.compressed,
            uncompressed: node.uncompressed,
            is_dir: node.is_dir,
            parts: node.parts.clone(),
        });
        if node.is_dir {
            *picked = Some(trail.clone());
        }
    }

    let is_leaf = !node.is_dir || node.children.is_empty();
    // When searching, expand matched folders past the depth limit to reveal the matches.
    let expand = !is_leaf && (depth < max_depth || (matches.is_some() && matched));

    if !expand {
        let col = dim_if(base_color, matched);
        painter.rect_filled(rect, Rounding::same(2.0), col);
        painter.rect_stroke(rect, Rounding::same(2.0), Stroke::new(1.0, Color32::from_black_alpha(70)));
        if matched {
            draw_label(painter, rect, &node.name, node.compressed, text_color_for(col), font_size);
        }
        return;
    }

    let bg = folder_bg(dark);
    painter.rect_filled(rect, Rounding::same(2.0), bg);
    painter.rect_stroke(rect, Rounding::same(2.0), Stroke::new(1.0, folder_border(dark)));

    let pad = 2.0;
    let fh = font_size + 4.0;
    let header_h = if rect.height() > fh + 12.0 && rect.width() > 56.0 {
        fh
    } else {
        0.0
    };
    if header_h > 0.0 {
        let hr = Rect::from_min_size(
            egui::pos2(rect.left() + pad + 1.0, rect.top() + 1.0),
            egui::vec2(rect.width() - 2.0 * pad - 2.0, header_h),
        );
        let sub = painter.with_clip_rect(hr.intersect(painter.clip_rect()));
        sub.text(
            hr.left_center(),
            Align2::LEFT_CENTER,
            format!("{}  {}", node.name, human(node.compressed)),
            FontId::proportional(font_size),
            text_color_for(bg),
        );
    }

    let inner = Rect::from_min_max(
        egui::pos2(rect.left() + pad, rect.top() + header_h.max(pad)),
        egui::pos2(rect.right() - pad, rect.bottom() - pad),
    );
    if inner.width() < MIN_SIZE || inner.height() < MIN_SIZE {
        return;
    }

    let weights: Vec<f64> = node.children.iter().map(|c| c.compressed.max(1) as f64).collect();
    let rects = squarify(&weights, inner);
    for (t, (child, crect)) in node.children.iter().zip(rects).enumerate() {
        let cr = crect.shrink(0.5);
        if cr.width() < 1.0 || cr.height() < 1.0 {
            continue;
        }
        let child_path = if path.is_empty() {
            child.name.clone()
        } else {
            format!("{}/{}", path, child.name)
        };
        trail.push(t);
        draw(painter, child, cr, depth + 1, max_depth, &child_path, pointer, font_size, dark, matches, hover, trail, picked);
        trail.pop();
    }
}

fn draw_label(painter: &egui::Painter, rect: Rect, name: &str, compressed: u64, col: Color32, font_size: f32) {
    if rect.width() <= font_size * 3.0 || rect.height() <= font_size + 3.0 {
        return;
    }
    let sub = painter.with_clip_rect(rect.shrink(2.0).intersect(painter.clip_rect()));
    sub.text(
        egui::pos2(rect.left() + 3.0, rect.top() + 2.0),
        Align2::LEFT_TOP,
        name,
        FontId::proportional(font_size),
        col,
    );
    if rect.height() > 2.0 * font_size + 6.0 {
        sub.text(
            egui::pos2(rect.left() + 3.0, rect.top() + font_size + 5.0),
            Align2::LEFT_TOP,
            human(compressed),
            FontId::proportional(font_size - 1.0),
            col,
        );
    }
}

/// A tooltip drawn directly at the mouse position (always shown when hovering a cell).
pub fn draw_tooltip(painter: &egui::Painter, bounds: Rect, ptr: Pos2, h: &Hover, font_size: f32) {
    let fs = font_size.max(11.0);
    let kind = if h.is_dir {
        "folder".to_string()
    } else if !h.parts.is_empty() {
        format!("asset \u{2022} {} files", h.parts.len())
    } else {
        "file".to_string()
    };
    let ratio = h.uncompressed as f64 / h.compressed.max(1) as f64;
    let l1 = format!("{}  ({kind})", h.name);
    let l2 = if h.path.is_empty() { "<root>".to_string() } else { h.path.clone() };
    let l3 = format!(
        "compressed {}   \u{2022}   uncompressed {}   \u{2022}   {:.2}x",
        human(h.compressed),
        human(h.uncompressed),
        ratio
    );

    let light = Color32::from_rgb(235, 235, 235);
    let g1 = painter.layout_no_wrap(l1, FontId::proportional(fs), light);
    let g2 = painter.layout_no_wrap(l2, FontId::proportional(fs - 1.0), Color32::from_rgb(165, 180, 195));
    let g3 = painter.layout_no_wrap(l3, FontId::proportional(fs - 1.0), Color32::from_rgb(215, 215, 215));
    let g4 = if h.parts.is_empty() {
        None
    } else {
        let s = h
            .parts
            .iter()
            .map(|p| format!(".{} {}", p.ext, human(p.compressed)))
            .collect::<Vec<_>>()
            .join("   \u{2022}   ");
        Some(painter.layout_no_wrap(s, FontId::proportional(fs - 1.0), Color32::from_rgb(188, 198, 172)))
    };

    let pad = 7.0;
    let gap = 2.0;
    let (s1, s2, s3) = (g1.size(), g2.size(), g3.size());
    let mut w = s1.x.max(s2.x).max(s3.x);
    let mut total_h = s1.y + s2.y + s3.y + gap * 2.0 + pad * 2.0;
    if let Some(g) = &g4 {
        w = w.max(g.size().x);
        total_h += g.size().y + gap;
    }
    w += pad * 2.0;
    // Never exceed the available area, so neither the box nor its text spills past the panel edge.
    let w = w.min(bounds.width());
    let total_h = total_h.min(bounds.height());

    let mut pos = ptr + egui::vec2(16.0, 16.0);
    if pos.x + w > bounds.right() {
        pos.x = (ptr.x - w - 16.0).max(bounds.left());
    }
    if pos.y + total_h > bounds.bottom() {
        pos.y = (ptr.y - total_h - 16.0).max(bounds.top());
    }
    let bg = Rect::from_min_size(pos, egui::vec2(w, total_h));
    painter.rect_filled(bg, Rounding::same(4.0), Color32::from_rgba_unmultiplied(18, 20, 26, 240));
    painter.rect_stroke(bg, Rounding::same(4.0), Stroke::new(1.0, Color32::from_rgb(85, 92, 105)));

    let tip = painter.with_clip_rect(bg.intersect(painter.clip_rect()));
    let x = pos.x + pad;
    let mut y = pos.y + pad;
    tip.galley(egui::pos2(x, y), g1, light);
    y += s1.y + gap;
    tip.galley(egui::pos2(x, y), g2, Color32::WHITE);
    y += s2.y + gap;
    tip.galley(egui::pos2(x, y), g3, Color32::WHITE);
    if let Some(g) = g4 {
        y += s3.y + gap;
        tip.galley(egui::pos2(x, y), g, Color32::WHITE);
    }
}

/// Squarified treemap. Returns one rect per input weight, in input order.
pub fn squarify(weights: &[f64], area: Rect) -> Vec<Rect> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = vec![Rect::NOTHING; n];
    let total: f64 = weights.iter().sum();
    if total <= 0.0 || area.width() <= 0.0 || area.height() <= 0.0 {
        return out;
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        weights[b]
            .partial_cmp(&weights[a])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let scale = (area.width() as f64 * area.height() as f64) / total;
    let areas: Vec<f64> = order.iter().map(|&i| (weights[i] * scale).max(0.0)).collect();

    let mut x = area.left() as f64;
    let mut y = area.top() as f64;
    let mut w = area.width() as f64;
    let mut h = area.height() as f64;
    let mut placed = vec![Rect::NOTHING; n];

    let mut i = 0;
    while i < areas.len() {
        let length = w.min(h);
        let mut k = i + 1;
        while k < areas.len() {
            let cur = worst(&areas[i..k], length);
            let nxt = worst(&areas[i..k + 1], length);
            if nxt > cur {
                break;
            }
            k += 1;
        }
        let row = &areas[i..k];
        let row_sum: f64 = row.iter().sum();
        if w <= h {
            let row_h = if w > 0.0 { row_sum / w } else { 0.0 };
            let mut cx = x;
            for (t, &a) in row.iter().enumerate() {
                let cw = if row_h > 0.0 { a / row_h } else { 0.0 };
                placed[i + t] =
                    Rect::from_min_size(egui::pos2(cx as f32, y as f32), egui::vec2(cw as f32, row_h as f32));
                cx += cw;
            }
            y += row_h;
            h -= row_h;
        } else {
            let col_w = if h > 0.0 { row_sum / h } else { 0.0 };
            let mut cy = y;
            for (t, &a) in row.iter().enumerate() {
                let ch = if col_w > 0.0 { a / col_w } else { 0.0 };
                placed[i + t] =
                    Rect::from_min_size(egui::pos2(x as f32, cy as f32), egui::vec2(col_w as f32, ch as f32));
                cy += ch;
            }
            x += col_w;
            w -= col_w;
        }
        i = k;
    }

    for (sorted_pos, &orig) in order.iter().enumerate() {
        out[orig] = placed[sorted_pos];
    }
    out
}

fn worst(areas: &[f64], length: f64) -> f64 {
    if areas.is_empty() || length <= 0.0 {
        return f64::INFINITY;
    }
    let s: f64 = areas.iter().sum();
    if s <= 0.0 {
        return f64::INFINITY;
    }
    let mut max = f64::MIN;
    let mut min = f64::MAX;
    for &a in areas {
        if a > max {
            max = a;
        }
        if a < min {
            min = a;
        }
    }
    if min <= 0.0 {
        return f64::INFINITY;
    }
    let l2 = length * length;
    let s2 = s * s;
    ((l2 * max) / s2).max(s2 / (l2 * min))
}

// ---------- diff rendering ----------

pub struct DiffHover {
    pub name: String,
    pub path: String,
    pub before: u64,
    pub after: u64,
}

pub fn diff_legend() -> [(&'static str, Color32); 5] {
    [
        ("grew", Color32::from_rgb(224, 96, 96)),
        ("shrank", Color32::from_rgb(96, 200, 96)),
        ("added", Color32::from_rgb(86, 156, 214)),
        ("removed", Color32::from_rgb(184, 110, 196)),
        ("unchanged", Color32::from_rgb(150, 154, 162)),
    ]
}

fn delta_str(d: i64) -> String {
    if d == 0 {
        "=".to_string()
    } else if d > 0 {
        format!("+{}", human(d as u64))
    } else {
        format!("-{}", human((-d) as u64))
    }
}

fn diff_color(before: u64, after: u64, percent: bool, threshold: u64, dark: bool) -> Color32 {
    if before == 0 && after > 0 {
        return Color32::from_rgb(86, 156, 214); // added
    }
    if after == 0 && before > 0 {
        return Color32::from_rgb(184, 110, 196); // removed
    }
    let abs = after.abs_diff(before); // u64, can't overflow (unlike `after as i64 - before as i64`)
    if abs < threshold {
        return if dark {
            Color32::from_rgb(72, 76, 84)
        } else {
            Color32::from_rgb(204, 207, 214)
        };
    }
    let denom = if percent { before.max(1) } else { before.max(after).max(1) };
    let frac = (abs as f32 / denom as f32).clamp(0.15, 1.0);
    if after >= before {
        Color32::from_rgb((150.0 + 85.0 * frac) as u8, (95.0 - 45.0 * frac) as u8, (95.0 - 45.0 * frac) as u8)
    } else {
        Color32::from_rgb((95.0 - 45.0 * frac) as u8, (150.0 + 70.0 * frac) as u8, (95.0 - 45.0 * frac) as u8)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_diff(
    painter: &egui::Painter,
    node: &DiffNode,
    rect: Rect,
    depth: usize,
    max_depth: usize,
    path: &str,
    pointer: Option<Pos2>,
    font_size: f32,
    dark: bool,
    changes_only: bool,
    percent: bool,
    threshold: u64,
    hover: &mut Option<DiffHover>,
    trail: &mut Vec<usize>,
    picked: &mut Option<Vec<usize>>,
) {
    if rect.width() < MIN_SIZE || rect.height() < MIN_SIZE {
        painter.rect_filled(rect, Rounding::ZERO, diff_color(node.before, node.after, percent, threshold, dark));
        return;
    }

    if pointer.is_some_and(|p| rect.contains(p)) {
        *hover = Some(DiffHover {
            name: node.name.clone(),
            path: path.to_string(),
            before: node.before,
            after: node.after,
        });
        if node.is_dir {
            *picked = Some(trail.clone());
        }
    }

    let is_leaf = !node.is_dir || node.children.is_empty();
    let expand = !is_leaf && depth < max_depth;

    if !expand {
        let col = diff_color(node.before, node.after, percent, threshold, dark);
        painter.rect_filled(rect, Rounding::same(2.0), col);
        painter.rect_stroke(rect, Rounding::same(2.0), Stroke::new(1.0, Color32::from_black_alpha(70)));
        draw_label(painter, rect, &node.name, node.size(), text_color_for(col), font_size);
        return;
    }

    let bg = folder_bg(dark);
    painter.rect_filled(rect, Rounding::same(2.0), bg);
    painter.rect_stroke(rect, Rounding::same(2.0), Stroke::new(1.0, folder_border(dark)));

    let pad = 2.0;
    let fh = font_size + 4.0;
    let header_h = if rect.height() > fh + 12.0 && rect.width() > 56.0 { fh } else { 0.0 };
    if header_h > 0.0 {
        let hr = Rect::from_min_size(
            egui::pos2(rect.left() + pad + 1.0, rect.top() + 1.0),
            egui::vec2(rect.width() - 2.0 * pad - 2.0, header_h),
        );
        let sub = painter.with_clip_rect(hr.intersect(painter.clip_rect()));
        sub.text(
            hr.left_center(),
            Align2::LEFT_CENTER,
            format!("{}  {}", node.name, delta_str(node.delta())),
            FontId::proportional(font_size),
            text_color_for(bg),
        );
    }

    let inner = Rect::from_min_max(
        egui::pos2(rect.left() + pad, rect.top() + header_h.max(pad)),
        egui::pos2(rect.right() - pad, rect.bottom() - pad),
    );
    if inner.width() < MIN_SIZE || inner.height() < MIN_SIZE {
        return;
    }

    let shown: Vec<(usize, &DiffNode)> = node
        .children
        .iter()
        .enumerate()
        .filter(|(_, c)| !changes_only || c.changed(threshold))
        .collect();
    let weights: Vec<f64> = shown.iter().map(|(_, c)| c.size().max(1) as f64).collect();
    let rects = squarify(&weights, inner);
    for ((orig, child), crect) in shown.iter().zip(rects) {
        let cr = crect.shrink(0.5);
        if cr.width() < 1.0 || cr.height() < 1.0 {
            continue;
        }
        let child_path = if path.is_empty() {
            child.name.clone()
        } else {
            format!("{}/{}", path, child.name)
        };
        trail.push(*orig);
        draw_diff(painter, child, cr, depth + 1, max_depth, &child_path, pointer, font_size, dark, changes_only, percent, threshold, hover, trail, picked);
        trail.pop();
    }
}

pub fn draw_diff_tooltip(painter: &egui::Painter, bounds: Rect, ptr: Pos2, h: &DiffHover, font_size: f32) {
    let fs = font_size.max(11.0);
    let delta = crate::diff::signed_delta(h.before, h.after);
    let status = if h.before == 0 {
        "added".to_string()
    } else if h.after == 0 {
        "removed".to_string()
    } else if delta == 0 {
        "unchanged".to_string()
    } else {
        format!("{:+.1}%", delta as f64 / h.before as f64 * 100.0)
    };

    let light = Color32::from_rgb(235, 235, 235);
    let g1 = painter.layout_no_wrap(h.name.clone(), FontId::proportional(fs), light);
    let path = if h.path.is_empty() { "<root>".to_string() } else { h.path.clone() };
    let g2 = painter.layout_no_wrap(path, FontId::proportional(fs - 1.0), Color32::from_rgb(165, 180, 195));
    let g3 = painter.layout_no_wrap(
        format!("{}  ->  {}", human(h.before), human(h.after)),
        FontId::proportional(fs),
        Color32::from_rgb(225, 225, 225),
    );
    let dcol = if delta > 0 {
        Color32::from_rgb(235, 120, 120)
    } else if delta < 0 {
        Color32::from_rgb(120, 210, 120)
    } else {
        light
    };
    let g4 = painter.layout_no_wrap(format!("{}   ({})", delta_str(delta), status), FontId::proportional(fs), dcol);

    let pad = 7.0;
    let gap = 2.0;
    let (s1, s2, s3, s4) = (g1.size(), g2.size(), g3.size(), g4.size());
    let w = (s1.x.max(s2.x).max(s3.x).max(s4.x) + pad * 2.0).min(bounds.width());
    let total_h = (s1.y + s2.y + s3.y + s4.y + gap * 3.0 + pad * 2.0).min(bounds.height());
    let mut pos = ptr + egui::vec2(16.0, 16.0);
    if pos.x + w > bounds.right() {
        pos.x = (ptr.x - w - 16.0).max(bounds.left());
    }
    if pos.y + total_h > bounds.bottom() {
        pos.y = (ptr.y - total_h - 16.0).max(bounds.top());
    }
    let bg = Rect::from_min_size(pos, egui::vec2(w, total_h));
    painter.rect_filled(bg, Rounding::same(4.0), Color32::from_rgba_unmultiplied(18, 20, 26, 240));
    painter.rect_stroke(bg, Rounding::same(4.0), Stroke::new(1.0, Color32::from_rgb(85, 92, 105)));
    let tip = painter.with_clip_rect(bg.intersect(painter.clip_rect()));
    let x = pos.x + pad;
    let mut y = pos.y + pad;
    tip.galley(egui::pos2(x, y), g1, light);
    y += s1.y + gap;
    tip.galley(egui::pos2(x, y), g2, Color32::WHITE);
    y += s2.y + gap;
    tip.galley(egui::pos2(x, y), g3, Color32::WHITE);
    y += s3.y + gap;
    tip.galley(egui::pos2(x, y), g4, dcol);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squarify_conserves_area_and_stays_in_bounds() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
        let weights = vec![6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let rects = squarify(&weights, area);
        assert_eq!(rects.len(), weights.len());
        let total: f32 = rects.iter().map(|r| r.width() * r.height()).sum();
        assert!((total - 200.0 * 100.0).abs() < 1.0, "area was {total}");
        for r in &rects {
            assert!(r.left() >= area.left() - 0.5 && r.right() <= area.right() + 0.5);
            assert!(r.top() >= area.top() - 0.5 && r.bottom() <= area.bottom() + 0.5);
        }
    }

    #[test]
    fn human_formats() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1024), "1.0 KB");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(1_048_576), "1.0 MB");
    }

    #[test]
    fn search_tokens_tolerate_separators_and_case() {
        // query is pre-lowercased by the caller; names are lowercased internally
        assert!(matches_search("Texture_Array.uasset", "texture"));
        assert!(matches_search("texture_array", "textur_")); // stray separator does not break it
        assert!(matches_search("texture_array", "texture_array"));
        assert!(matches_search("texture_array", "array texture")); // all tokens must be present
        assert!(!matches_search("texture_array", "mesh"));
        assert!(matches_search("anything", "")); // empty query matches all
    }
}
