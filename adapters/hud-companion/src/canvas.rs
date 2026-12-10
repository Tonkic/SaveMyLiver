//! Pure-Rust anti-aliased premultiplied-BGRA software canvas for the floating glass HUD.
//!
//! Pixel layout is 32-bit premultiplied BGRA stored in `u32` as `0xAARRGGBB` on little-endian
//! systems, matching both Win32 top-down 32bpp DIBs (`UpdateLayeredWindow` with `AC_SRC_ALPHA`)
//! and GDI+ `PixelFormat32bppPARGB` (`0x000E200B`).

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha_scale(self, scale: f32) -> Self {
        let a = ((f32::from(self.a) * scale).round()).clamp(0.0, 255.0) as u8;
        Self { a, ..self }
    }

    pub const fn to_gdiplus_argb(self) -> u32 {
        ((self.a as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone)]
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        Self {
            width: w,
            height: h,
            pixels: vec![0u32; (w as usize) * (h as usize)],
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, alpha_f: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || alpha_f <= 0.001 {
            return;
        }
        let sa = alpha_f.clamp(0.0, 1.0);
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        let dst = self.pixels[idx];

        let da = ((dst >> 24) & 0xFF) as f32 / 255.0;
        let dr = ((dst >> 16) & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let db = (dst & 0xFF) as f32;

        let inv_sa = 1.0 - sa;
        let out_a = (sa + da * inv_sa).clamp(0.0, 1.0);
        let out_r = (f32::from(r) * sa + dr * inv_sa).clamp(0.0, 255.0);
        let out_g = (f32::from(g) * sa + dg * inv_sa).clamp(0.0, 255.0);
        let out_b = (f32::from(b) * sa + db * inv_sa).clamp(0.0, 255.0);

        self.pixels[idx] = (((out_a * 255.0).round() as u32) << 24)
            | ((out_r.round() as u32) << 16)
            | ((out_g.round() as u32) << 8)
            | (out_b.round() as u32);
    }

    /// Soft analytical drop shadow around a rounded rectangle.
    pub fn draw_drop_shadow(&mut self, rect: RectF, radius: f32, spread: f32, y_offset: f32, max_alpha: u8) {
        if spread <= 0.5 || max_alpha == 0 {
            return;
        }
        let shadow_rect = RectF::new(rect.x, rect.y + y_offset, rect.w, rect.h);
        let x0 = (shadow_rect.x - spread).floor().max(0.0) as i32;
        let y0 = (shadow_rect.y - spread).floor().max(0.0) as i32;
        let x1 = (shadow_rect.x + shadow_rect.w + spread).ceil().min(self.width as f32) as i32;
        let y1 = (shadow_rect.y + shadow_rect.h + spread).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(max_alpha) / 255.0;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sd_round_rect(px, py, shadow_rect, radius);
                if d < spread {
                    let t = (1.0 - (d.max(0.0) / spread)).clamp(0.0, 1.0);
                    // Smooth cubic falloff mimics Gaussian blur cleanly
                    let falloff = t * t * (3.0 - 2.0 * t) * t;
                    self.blend_pixel(x, y, 4, 7, 14, base_a * falloff);
                }
            }
        }
    }

    /// Anti-aliased vertical gradient rounded rectangle.
    pub fn fill_round_rect_gradient(&mut self, rect: RectF, radius: f32, top: Rgba, bottom: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let x0 = (rect.x - 1.0).floor().max(0.0) as i32;
        let y0 = (rect.y - 1.0).floor().max(0.0) as i32;
        let x1 = (rect.x + rect.w + 1.0).ceil().min(self.width as f32) as i32;
        let y1 = (rect.y + rect.h + 1.0).ceil().min(self.height as f32) as i32;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - rect.y) / rect.h).clamp(0.0, 1.0);
            let cr = lerp_u8(top.r, bottom.r, ty);
            let cg = lerp_u8(top.g, bottom.g, ty);
            let cb = lerp_u8(top.b, bottom.b, ty);
            let ca = (f32::from(top.a) + (f32::from(bottom.a) - f32::from(top.a)) * ty) / 255.0;

            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sd_round_rect(px, py, rect, r);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, cr, cg, cb, ca * cov);
                }
            }
        }
    }

    /// Anti-aliased horizontal gradient rounded rectangle (ideal for progress bars).
    pub fn fill_round_rect_hgradient(&mut self, rect: RectF, radius: f32, left: Rgba, right: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let x0 = (rect.x - 1.0).floor().max(0.0) as i32;
        let y0 = (rect.y - 1.0).floor().max(0.0) as i32;
        let x1 = (rect.x + rect.w + 1.0).ceil().min(self.width as f32) as i32;
        let y1 = (rect.y + rect.h + 1.0).ceil().min(self.height as f32) as i32;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sd_round_rect(px, py, rect, r);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let tx = ((px - rect.x) / rect.w).clamp(0.0, 1.0);
                    let cr = lerp_u8(left.r, right.r, tx);
                    let cg = lerp_u8(left.g, right.g, tx);
                    let cb = lerp_u8(left.b, right.b, tx);
                    let ca = (f32::from(left.a) + (f32::from(right.a) - f32::from(left.a)) * tx) / 255.0;
                    self.blend_pixel(x, y, cr, cg, cb, ca * cov);
                }
            }
        }
    }

    pub fn fill_round_rect(&mut self, rect: RectF, radius: f32, color: Rgba) {
        self.fill_round_rect_gradient(rect, radius, color, color);
    }

    /// Anti-aliased inner/outer stroke around a rounded rectangle.
    pub fn stroke_round_rect(&mut self, rect: RectF, radius: f32, thickness: f32, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 || thickness <= 0.0 || color.a == 0 {
            return;
        }
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let half_t = thickness * 0.5;
        let pad = half_t + 1.5;
        let x0 = (rect.x - pad).floor().max(0.0) as i32;
        let y0 = (rect.y - pad).floor().max(0.0) as i32;
        let x1 = (rect.x + rect.w + pad).ceil().min(self.width as f32) as i32;
        let y1 = (rect.y + rect.h + pad).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = (sd_round_rect(px, py, rect, r) + half_t).abs() - half_t;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        if radius <= 0.0 || color.a == 0 {
            return;
        }
        let x0 = (cx - radius - 1.0).floor().max(0.0) as i32;
        let y0 = (cy - radius - 1.0).floor().max(0.0) as i32;
        let x1 = (cx + radius + 1.0).ceil().min(self.width as f32) as i32;
        let y1 = (cy + radius + 1.0).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - radius;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: Rgba) {
        if rx <= 0.5 || ry <= 0.5 || color.a == 0 {
            return;
        }
        let x0 = (cx - rx - 1.5).floor().max(0.0) as i32;
        let y0 = (cy - ry - 1.5).floor().max(0.0) as i32;
        let x1 = (cx + rx + 1.5).ceil().min(self.width as f32) as i32;
        let y1 = (cy + ry + 1.5).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;
        let scale = rx.min(ry);

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ny = (py - cy) / ry;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let nx = (px - cx) / rx;
                let r = (nx * nx + ny * ny).sqrt();
                let d = (r - 1.0) * scale;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Rgba) {
        if radius <= 0.0 || thickness <= 0.0 || color.a == 0 {
            return;
        }
        let half_t = thickness * 0.5;
        let pad = radius + half_t + 1.5;
        let x0 = (cx - pad).floor().max(0.0) as i32;
        let y0 = (cy - pad).floor().max(0.0) as i32;
        let x1 = (cx + pad).ceil().min(self.width as f32) as i32;
        let y1 = (cy + pad).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                let d = (dist - radius).abs() - half_t;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    /// Anti-aliased line segment with rounded caps (for crisp vector header icons).
    pub fn draw_line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: Rgba) {
        if thickness <= 0.0 || color.a == 0 {
            return;
        }
        let half_t = thickness * 0.5;
        let pad = half_t + 1.5;
        let min_x = x0.min(x1);
        let max_x = x0.max(x1);
        let min_y = y0.min(y1);
        let max_y = y0.max(y1);
        let bx0 = (min_x - pad).floor().max(0.0) as i32;
        let by0 = (min_y - pad).floor().max(0.0) as i32;
        let bx1 = (max_x + pad).ceil().min(self.width as f32) as i32;
        let by1 = (max_y + pad).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        let vx = x1 - x0;
        let vy = y1 - y0;
        let len_sq = vx * vx + vy * vy;

        for y in by0..by1 {
            let py = y as f32 + 0.5;
            for x in bx0..bx1 {
                let px = x as f32 + 0.5;
                let t = if len_sq > 1e-6 {
                    (((px - x0) * vx + (py - y0) * vy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let proj_x = x0 + t * vx;
                let proj_y = y0 + t * vy;
                let d = ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt() - half_t;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    /// Top specular rim line: transparent -> center accent -> transparent.
    pub fn draw_specular_rim(&mut self, x: f32, y: f32, width: f32, thickness: f32, color: Rgba) {
        if width <= 2.0 || color.a == 0 {
            return;
        }
        let x0 = x.floor().max(0.0) as i32;
        let x1 = (x + width).ceil().min(self.width as f32) as i32;
        let y0 = (y - thickness * 0.5).floor().max(0.0) as i32;
        let y1 = (y + thickness * 0.5 + 1.0).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        for py_i in y0..y1 {
            let py = py_i as f32 + 0.5;
            let vy = (1.0 - ((py - y).abs() / thickness.max(0.75))).clamp(0.0, 1.0);
            if vy <= 0.0 {
                continue;
            }
            for px_i in x0..x1 {
                let px = px_i as f32 + 0.5;
                let t = ((px - x) / width).clamp(0.0, 1.0);
                let edge_fade = (1.0 - (t * 2.0 - 1.0).abs()).powf(1.3);
                self.blend_pixel(px_i, py_i, color.r, color.g, color.b, base_a * vy * edge_fade);
            }
        }
    }

    /// Anti-aliased filled triangle (used for play button & speech bubble pointer).
    pub fn fill_triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: Rgba) {
        if color.a == 0 {
            return;
        }
        let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
        let max_x = a.0.max(b.0).max(c.0).ceil().min(self.width as f32) as i32;
        let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
        let max_y = a.1.max(b.1).max(c.1).ceil().min(self.height as f32) as i32;
        let base_a = f32::from(color.a) / 255.0;

        let orient = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        let sign = if orient >= 0.0 { 1.0 } else { -1.0 };

        let edges = [(a, b), (b, c), (c, a)];
        let edge_lens: [f32; 3] = [
            ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-5),
            ((c.0 - b.0).powi(2) + (c.1 - b.1).powi(2)).sqrt().max(1e-5),
            ((a.0 - c.0).powi(2) + (a.1 - c.1).powi(2)).sqrt().max(1e-5),
        ];

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let mut min_dist = f32::INFINITY;
                for (idx, (p0, p1)) in edges.iter().enumerate() {
                    let cross = ((p1.0 - p0.0) * (py - p0.1) - (p1.1 - p0.1) * (px - p0.0)) * sign;
                    let d = cross / edge_lens[idx];
                    if d < min_dist {
                        min_dist = d;
                    }
                }
                let cov = (min_dist + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color.r, color.g, color.b, base_a * cov);
                }
            }
        }
    }

    /// Linearly crossfade premultiplied-BGRA pixels from `prev` toward `self` by `weight_curr`
    /// in `[0.0, 1.0]`. Used for butter-smooth ~240ms pose transitions on desktop pets.
    pub fn blend_from(&mut self, prev: &Canvas, weight_curr: f32) {
        if self.width != prev.width || self.height != prev.height {
            return;
        }
        let w = (weight_curr.clamp(0.0, 1.0) * 256.0).round() as u32;
        if w >= 256 {
            return;
        }
        if w == 0 {
            self.pixels.copy_from_slice(&prev.pixels);
            return;
        }
        let inv = 256 - w;
        for (dst, &src) in self.pixels.iter_mut().zip(prev.pixels.iter()) {
            let c = *dst;
            if c == src {
                continue;
            }
            let a = (((src >> 24) & 0xFF) * inv + ((c >> 24) & 0xFF) * w + 128) >> 8;
            let r = (((src >> 16) & 0xFF) * inv + ((c >> 16) & 0xFF) * w + 128) >> 8;
            let g = (((src >> 8) & 0xFF) * inv + ((c >> 8) & 0xFF) * w + 128) >> 8;
            let b = ((src & 0xFF) * inv + (c & 0xFF) * w + 128) >> 8;
            *dst = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }

    /// Composite a premultiplied-BGRA source canvas centered at `(dst_cx, dst_cy)` clipped
    /// to an anti-aliased circle of `radius`. Used for crisp mini mascot portraits in the header.
    pub fn blit_circle_avatar(&mut self, src: &Canvas, dst_cx: f32, dst_cy: f32, radius: f32) {
        if src.width <= 0 || src.height <= 0 || radius <= 0.5 {
            return;
        }
        let x0 = (dst_cx - (src.width as f32) * 0.5).round() as i32;
        let y0 = (dst_cy - (src.height as f32) * 0.5).round() as i32;
        for sy in 0..src.height {
            let dy = y0 + sy;
            if dy < 0 || dy >= self.height {
                continue;
            }
            let py = dy as f32 + 0.5 - dst_cy;
            for sx in 0..src.width {
                let dx = x0 + sx;
                if dx < 0 || dx >= self.width {
                    continue;
                }
                let px = dx as f32 + 0.5 - dst_cx;
                let dist = (px * px + py * py).sqrt();
                let mask = (radius - dist + 0.5).clamp(0.0, 1.0);
                if mask <= 0.0 {
                    continue;
                }
                let spx = src.pixels[(sy * src.width + sx) as usize];
                let sa = ((spx >> 24) & 0xFF) as f32;
                if sa <= 0.0 {
                    continue;
                }
                // Premultiplied source scaled by circular AA mask, composited over premultiplied dst
                let sr = (((spx >> 16) & 0xFF) as f32) * mask / 255.0;
                let sg = (((spx >> 8) & 0xFF) as f32) * mask / 255.0;
                let sb = ((spx & 0xFF) as f32) * mask / 255.0;
                let sa_m = (sa * mask / 255.0).clamp(0.0, 1.0);
                let inv = 1.0 - sa_m;

                let idx = (dy * self.width + dx) as usize;
                let dpx = self.pixels[idx];
                let da = ((dpx >> 24) & 0xFF) as f32 / 255.0;
                let dr = ((dpx >> 16) & 0xFF) as f32 / 255.0;
                let dg = ((dpx >> 8) & 0xFF) as f32 / 255.0;
                let db = (dpx & 0xFF) as f32 / 255.0;

                let oa = (sa_m + da * inv).clamp(0.0, 1.0);
                let or = (sr + dr * inv).clamp(0.0, 1.0);
                let og = (sg + dg * inv).clamp(0.0, 1.0);
                let ob = (sb + db * inv).clamp(0.0, 1.0);
                self.pixels[idx] = ((oa * 255.0).round() as u32) << 24
                    | ((or * 255.0).round() as u32) << 16
                    | ((og * 255.0).round() as u32) << 8
                    | ((ob * 255.0).round() as u32);
            }
        }
    }
}

#[inline]
fn sd_round_rect(px: f32, py: f32, rect: RectF, radius: f32) -> f32 {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let hx = (rect.w * 0.5 - radius).max(0.0);
    let hy = (rect.h * 0.5 - radius).max(0.0);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - radius
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_round_rect_and_shadow_render_cleanly() {
        let mut canvas = Canvas::new(64, 64);
        let panel = RectF::new(10.0, 10.0, 44.0, 44.0);
        canvas.draw_drop_shadow(panel, 10.0, 8.0, 2.0, 120);
        canvas.fill_round_rect_gradient(
            panel,
            10.0,
            Rgba::new(15, 22, 36, 220),
            Rgba::new(22, 30, 48, 235),
        );
        canvas.stroke_round_rect(panel, 10.0, 1.0, Rgba::new(255, 255, 255, 36));
        canvas.fill_circle(32.0, 32.0, 4.0, Rgba::new(56, 189, 248, 255));

        // Center pixel should be opaque cyan circle
        let center = canvas.pixels[32 * 64 + 32];
        assert_eq!((center >> 24) & 0xFF, 255);
        assert_eq!((center >> 16) & 0xFF, 56);

        // Far corner (0, 0) outside shadow should remain fully transparent
        assert_eq!(canvas.pixels[0], 0);

        // Shadow region just outside bottom edge should have non-zero soft alpha
        let shadow_px = canvas.pixels[57 * 64 + 32];
        let shadow_a = (shadow_px >> 24) & 0xFF;
        assert!(shadow_a > 0 && shadow_a < 130);

        // Crossfade blend interpolates premultiplied channels cleanly
        let mut a = Canvas::new(4, 4);
        let mut b = Canvas::new(4, 4);
        a.pixels.fill(0xFF00_0000);
        b.pixels.fill(0xFFFF_FFFF);
        b.blend_from(&a, 0.5);
        assert_eq!((b.pixels[0] >> 24) & 0xFF, 255);
        let r = (b.pixels[0] >> 16) & 0xFF;
        assert!((126..=130).contains(&r));

        // Circular avatar blit clips corners outside radius while keeping center opaque
        let mut av_src = Canvas::new(16, 16);
        av_src.fill_round_rect(RectF::new(0.0, 0.0, 16.0, 16.0), 0.0, Rgba::new(77, 107, 254, 255));
        let mut av_dst = Canvas::new(24, 24);
        av_dst.blit_circle_avatar(&av_src, 12.0, 12.0, 7.0);
        assert_eq!((av_dst.pixels[12 * 24 + 12] >> 24) & 0xFF, 255);
        assert_eq!((av_dst.pixels[4 * 24 + 4] >> 24) & 0xFF, 0);
    }
}
