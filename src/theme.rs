use eframe::egui::{
    self, Color32, ColorImage, FontData, FontDefinitions, FontFamily, FontId, Margin, Mesh,
    Painter, Pos2, Rect, Response, Rounding, Sense, Shadow, Stroke, TextureHandle, TextureOptions,
    Ui, Vec2,
};

use crate::models::ProviderKind;

pub const SPOTIFY_GREEN: Color32 = Color32::from_rgb(30, 215, 96);
pub const YT_CORAL: Color32 = Color32::from_rgb(255, 72, 104);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(246, 247, 251);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 162, 180);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(102, 110, 128);

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Semibold".into()))
}

pub fn body_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let regular_candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    let semibold_candidates = [
        r"C:\Windows\Fonts\seguisb.ttf",
        r"C:\Windows\Fonts\segoeuib.ttf",
        "/System/Library/Fonts/SFNSDisplay.ttf",
    ];

    let mut loaded_regular = false;
    for path in regular_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("sys_regular".to_owned(), FontData::from_owned(bytes));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "sys_regular".to_owned());
            }
            loaded_regular = true;
            break;
        }
    }

    let mut loaded_semi = false;
    for path in semibold_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("sys_semibold".to_owned(), FontData::from_owned(bytes));
            fonts.families.insert(
                FontFamily::Name("Semibold".into()),
                vec!["sys_semibold".to_owned()],
            );
            loaded_semi = true;
            break;
        }
    }

    if !loaded_semi {
        let fallback = if loaded_regular {
            vec!["sys_regular".to_owned()]
        } else {
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default()
        };
        fonts
            .families
            .insert(FontFamily::Name("Semibold".into()), fallback);
    }

    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy)]
pub struct GlassTheme {
    /// Backdrop opacity over OS Acrylic desktop blur (110..248)
    pub backdrop_alpha: u8,
    /// Subtlety of blurred ambient album color pools (0.10..0.55)
    pub glow_intensity: f32,
    /// Surface frost tint (4..16 in linear-calibrated alpha)
    pub surface_tint: u8,
    pub accent_rgb: [f32; 3],
    pub secondary_rgb: [f32; 3],
}

impl Default for GlassTheme {
    fn default() -> Self {
        Self {
            backdrop_alpha: 196,
            glow_intensity: 0.28,
            surface_tint: 7,
            accent_rgb: [132.0, 94.0, 247.0],
            secondary_rgb: [45.0, 58.0, 128.0],
        }
    }
}

impl GlassTheme {
    pub fn accent(&self) -> Color32 {
        Color32::from_rgb(
            self.accent_rgb[0].clamp(0.0, 255.0) as u8,
            self.accent_rgb[1].clamp(0.0, 255.0) as u8,
            self.accent_rgb[2].clamp(0.0, 255.0) as u8,
        )
    }

    pub fn lerp_palette(&mut self, target_a: [u8; 3], target_b: [u8; 3], dt: f32) {
        let speed = (dt * 2.8).clamp(0.0, 1.0);
        for i in 0..3 {
            self.accent_rgb[i] += (target_a[i] as f32 - self.accent_rgb[i]) * speed;
            self.secondary_rgb[i] += (target_b[i] as f32 - self.secondary_rgb[i]) * speed;
        }
    }

    pub fn configure_egui(&self, ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = Color32::from_rgba_unmultiplied(12, 13, 19, 235);
        visuals.override_text_color = Some(TEXT_PRIMARY);

        visuals.widgets.noninteractive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 6);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

        visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 10));
        visuals.widgets.inactive.rounding = Rounding::same(10.0);

        visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 14);
        visuals.widgets.hovered.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
        visuals.widgets.hovered.rounding = Rounding::same(10.0);

        visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 20);
        visuals.widgets.active.rounding = Rounding::same(10.0);

        let acc = self.accent();
        visuals.selection.bg_fill =
            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 70);
        visuals.selection.stroke = Stroke::new(1.0_f32, acc);
        visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(255, 255, 255, 7);
        ctx.set_visuals(visuals);
    }
}

/// Deep velvety obsidian blurred aurora canvas (subtle moody Apple Music atmospheric blur,
/// zero glossy/cyan wash).
pub struct BlurredAuroraCanvas {
    w: usize,
    h: usize,
    buf_a: Vec<[f32; 3]>,
    buf_b: Vec<[f32; 3]>,
    tex: Option<TextureHandle>,
}

impl BlurredAuroraCanvas {
    pub fn new() -> Self {
        let w = 64;
        let h = 40;
        Self {
            w,
            h,
            buf_a: vec![[0.0; 3]; w * h],
            buf_b: vec![[0.0; 3]; w * h],
            tex: None,
        }
    }

    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        painter: &Painter,
        rect: Rect,
        time: f64,
        theme: &GlassTheme,
    ) {
        let w = self.w;
        let h = self.h;
        let t = time as f32 * 0.12;

        // Slow, calm drifting ambient pools
        let c1 = (0.34 + 0.08 * t.sin(), 0.22 + 0.07 * t.cos());
        let c2 = (0.78 + 0.07 * (t + 2.0).cos(), 0.72 + 0.08 * (t + 1.1).sin());
        let c3 = (0.52 + 0.10 * (t * 0.7 + 3.5).sin(), 0.88 + 0.06 * (t * 0.8).cos());

        let acc = theme.accent_rgb;
        let sec = theme.secondary_rgb;
        let glow = theme.glow_intensity;

        // Rich deep obsidian base (#090A0F)
        let base = [9.0_f32, 10.0, 15.0];

        for y in 0..h {
            let uv_y = y as f32 / (h - 1) as f32;
            for x in 0..w {
                let uv_x = x as f32 / (w - 1) as f32;

                let d1 = dist_sq(uv_x, uv_y, c1.0, c1.1);
                let d2 = dist_sq(uv_x, uv_y, c2.0, c2.1);
                let d3 = dist_sq(uv_x, uv_y, c3.0, c3.1);

                let w1 = (-d1 * 4.2).exp() * glow;
                let w2 = (-d2 * 3.8).exp() * (glow * 0.85);
                let w3 = (-d3 * 5.0).exp() * (glow * 0.55);

                let r = base[0] + acc[0] * w1 + sec[0] * w2 + acc[0] * 0.5 * w3;
                let g = base[1] + acc[1] * w1 + sec[1] * w2 + sec[1] * 0.6 * w3;
                let b = base[2] + acc[2] * w1 + sec[2] * w2 + acc[2] * 0.7 * w3;

                self.buf_a[y * w + x] = [r, g, b];
            }
        }

        // 2 passes of separable Gaussian blur
        for _ in 0..2 {
            blur_horizontal(&self.buf_a, &mut self.buf_b, w, h);
            blur_vertical(&self.buf_b, &mut self.buf_a, w, h);
        }

        let alpha = theme.backdrop_alpha;
        let mut pixels = Vec::with_capacity(w * h);
        for px in &self.buf_a {
            pixels.push(Color32::from_rgba_unmultiplied(
                px[0].clamp(0.0, 255.0) as u8,
                px[1].clamp(0.0, 255.0) as u8,
                px[2].clamp(0.0, 255.0) as u8,
                alpha,
            ));
        }

        let img = ColorImage {
            size: [w, h],
            pixels,
        };

        match &mut self.tex {
            Some(handle) => handle.set(img, TextureOptions::LINEAR),
            None => {
                self.tex = Some(ctx.load_texture(
                    "lumina_blurred_aurora",
                    img,
                    TextureOptions::LINEAR,
                ));
            }
        }

        if let Some(ref handle) = self.tex {
            let uv = Rect::from_min_max(Pos2::new(0.03, 0.03), Pos2::new(0.97, 0.97));
            painter.image(handle.id(), rect, uv, Color32::WHITE);
        }

        // Subtle outer 1px window border so the frameless window has a crisp crystal edge
        painter.rect_stroke(
            rect.shrink(0.5),
            Rounding::same(12.0),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 11)),
        );
    }
}

#[inline]
fn dist_sq(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = (x1 - x2) * 1.4;
    let dy = y1 - y2;
    dx * dx + dy * dy
}

fn blur_horizontal(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize) {
    const K: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = [0.0_f32; 3];
            for (i, &weight) in K.iter().enumerate() {
                let sx = (x as isize + i as isize - 2).clamp(0, (w - 1) as isize) as usize;
                let p = src[row + sx];
                acc[0] += p[0] * weight;
                acc[1] += p[1] * weight;
                acc[2] += p[2] * weight;
            }
            dst[row + x] = acc;
        }
    }
}

fn blur_vertical(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize) {
    const K: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0_f32; 3];
            for (i, &weight) in K.iter().enumerate() {
                let sy = (y as isize + i as isize - 2).clamp(0, (h - 1) as isize) as usize;
                let p = src[sy * w + x];
                acc[0] += p[0] * weight;
                acc[1] += p[1] * weight;
                acc[2] += p[2] * weight;
            }
            dst[y * w + x] = acc;
        }
    }
}

/// Matte velvety translucent card (NO Vista glossy white top sheen, NO thick chalky border).
pub fn show_matte_glass_card<R>(
    ui: &mut Ui,
    theme: GlassTheme,
    rounding: f32,
    padding: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(
            255,
            255,
            255,
            theme.surface_tint,
        ))
        .rounding(Rounding::same(rounding))
        .inner_margin(padding)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        ))
        .show(ui, add_contents)
}

/// Floating iOS Dynamic-Island / visionOS dark frosted capsule (for the bottom player bar).
pub fn floating_capsule_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(15, 17, 24, 218))
        .rounding(Rounding::same(22.0))
        .inner_margin(Margin::symmetric(18.0, 10.0))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, 15),
        ))
        .shadow(Shadow {
            offset: Vec2::new(0.0, 14.0),
            blur: 36.0,
            spread: 0.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
        })
}

/// Unique minimalist editorial album sleeve artwork (zero plastic glare, zero cartoon music note).
pub fn draw_editorial_cover(
    ui: &mut Ui,
    size: Vec2,
    color_a: [u8; 3],
    color_b: [u8; 3],
    rounding: f32,
    seed: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();

    let ca = Color32::from_rgb(color_a[0], color_a[1], color_a[2]);
    let cb = Color32::from_rgb(color_b[0], color_b[1], color_b[2]);
    let dark = Color32::from_rgb(
        (color_b[0] / 2).max(10),
        (color_b[1] / 2).max(10),
        (color_b[2] / 2).max(16),
    );

    // Subtle soft shadow behind larger covers
    if size.x >= 80.0 {
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 6.0)),
            Rounding::same(rounding),
            Color32::from_rgba_unmultiplied(0, 0, 0, 90),
        );
    }

    painter.rect_filled(rect, Rounding::same(rounding), dark);

    let inner = rect.shrink(0.5);
    let mut mesh = Mesh::default();
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(inner.left_top(), ca);
    mesh.colored_vertex(inner.right_top(), cb);
    mesh.colored_vertex(inner.right_bottom(), dark);
    mesh.colored_vertex(inner.left_bottom(), cb);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);

    let clipped = painter.with_clip_rect(inner);
    clipped.add(mesh);

    // Deterministic minimal editorial graphic motif per album/track
    let hash = seed
        .bytes()
        .fold(0_u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    let s = size.x.min(size.y);

    match hash % 4 {
        0 => {
            // Minimalist Vinyl / Orbit concentric hairlines
            let c = rect.center();
            clipped.circle_stroke(
                c,
                s * 0.34,
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
            );
            clipped.circle_stroke(
                c,
                s * 0.21,
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
            );
            clipped.circle_filled(c, (s * 0.07).max(2.0), ca);
        }
        1 => {
            // Solar Horizon: glowing minimal disc over dark horizon plane
            let sun_c = Pos2::new(rect.center().x, rect.top() + s * 0.44);
            clipped.circle_filled(
                sun_c,
                s * 0.25,
                Color32::from_rgba_unmultiplied(255, 236, 210, 175),
            );
            let horizon = Rect::from_min_max(
                Pos2::new(rect.left(), rect.top() + s * 0.54),
                rect.max,
            );
            clipped.rect_filled(
                horizon,
                Rounding {
                    nw: 0.0,
                    ne: 0.0,
                    sw: rounding,
                    se: rounding,
                },
                Color32::from_rgba_unmultiplied(10, 12, 20, 185),
            );
        }
        2 => {
            // Bauhaus overlapping translucent spheres
            clipped.circle_filled(
                Pos2::new(rect.left() + s * 0.38, rect.center().y),
                s * 0.27,
                Color32::from_rgba_unmultiplied(255, 255, 255, 32),
            );
            clipped.circle_filled(
                Pos2::new(rect.left() + s * 0.64, rect.center().y),
                s * 0.27,
                Color32::from_rgba_unmultiplied(10, 12, 20, 95),
            );
        }
        _ => {
            // Off-center editorial geometric ring
            clipped.circle_stroke(
                Pos2::new(rect.right() - s * 0.22, rect.bottom() - s * 0.22),
                s * 0.46,
                Stroke::new(
                    (s * 0.04).clamp(1.2, 4.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                ),
            );
        }
    }

    // Whisper-thin inner rim (alpha 14, NOT shiny plastic)
    painter.rect_stroke(
        rect,
        Rounding::same(rounding),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
    );

    resp
}

// ---------------------------------------------------------------------------
// Minimalist Bare Vector Icons & Controls (NO grey circle borders!)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum NavIcon {
    Home,
    Search,
    Playlists,
    Heart,
    Sliders,
}

pub fn draw_nav_icon(painter: &Painter, center: Pos2, icon: NavIcon, color: Color32) {
    let st = Stroke::new(1.45_f32, color);
    match icon {
        NavIcon::Home => {
            let roof = vec![
                Pos2::new(center.x - 6.0, center.y - 0.5),
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x + 6.0, center.y - 0.5),
            ];
            painter.add(egui::Shape::line(roof, st));
            let body = vec![
                Pos2::new(center.x - 4.2, center.y - 1.0),
                Pos2::new(center.x - 4.2, center.y + 5.5),
                Pos2::new(center.x + 4.2, center.y + 5.5),
                Pos2::new(center.x + 4.2, center.y - 1.0),
            ];
            painter.add(egui::Shape::line(body, st));
        }
        NavIcon::Search => {
            let c = Pos2::new(center.x - 1.0, center.y - 1.0);
            painter.circle_stroke(c, 4.4, st);
            painter.line_segment(
                [
                    Pos2::new(c.x + 3.2, c.y + 3.2),
                    Pos2::new(center.x + 5.6, center.y + 5.6),
                ],
                st,
            );
        }
        NavIcon::Playlists => {
            for (i, w) in [10.5_f32, 10.5, 7.0].iter().enumerate() {
                let y = center.y - 4.0 + i as f32 * 4.0;
                painter.line_segment(
                    [Pos2::new(center.x - 5.2, y), Pos2::new(center.x - 5.2 + w, y)],
                    st,
                );
            }
        }
        NavIcon::Heart => draw_heart_icon(painter, center, 5.2, color, false),
        NavIcon::Sliders => {
            for (i, kx) in [-2.0_f32, 2.2, -1.0].iter().enumerate() {
                let y = center.y - 4.2 + i as f32 * 4.2;
                painter.line_segment(
                    [Pos2::new(center.x - 5.5, y), Pos2::new(center.x + 5.5, y)],
                    Stroke::new(1.25_f32, color),
                );
                painter.circle_filled(Pos2::new(center.x + kx, y), 1.8, color);
            }
        }
    }
}

pub fn draw_heart_icon(painter: &Painter, center: Pos2, r: f32, color: Color32, filled: bool) {
    let mut pts = Vec::with_capacity(28);
    for i in 0..28 {
        let t = (i as f32 / 28.0) * std::f32::consts::TAU;
        let x = 16.0 * t.sin().powi(3);
        let y = -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
        pts.push(Pos2::new(
            center.x + x * (r / 17.0),
            center.y + y * (r / 17.0) + r * 0.08,
        ));
    }
    if filled {
        painter.add(egui::Shape::convex_polygon(
            pts,
            color,
            Stroke::new(1.1_f32, color),
        ));
        painter.circle_filled(
            Pos2::new(center.x - r * 0.44, center.y - r * 0.24),
            r * 0.46,
            color,
        );
        painter.circle_filled(
            Pos2::new(center.x + r * 0.44, center.y - r * 0.24),
            r * 0.46,
            color,
        );
    } else {
        pts.push(pts[0]);
        painter.add(egui::Shape::line(pts, Stroke::new(1.35_f32, color)));
    }
}

pub fn draw_plus_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let st = Stroke::new(1.4_f32, color);
    painter.line_segment(
        [Pos2::new(center.x - r, center.y), Pos2::new(center.x + r, center.y)],
        st,
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - r), Pos2::new(center.x, center.y + r)],
        st,
    );
}

pub fn draw_skip_icon(painter: &Painter, center: Pos2, r: f32, next: bool, color: Color32) {
    let dir = if next { 1.0_f32 } else { -1.0_f32 };
    let tri = vec![
        Pos2::new(center.x - dir * r * 0.72, center.y - r * 0.70),
        Pos2::new(center.x + dir * r * 0.40, center.y),
        Pos2::new(center.x - dir * r * 0.72, center.y + r * 0.70),
    ];
    painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
    let bar_x = center.x + dir * r * 0.62;
    painter.line_segment(
        [Pos2::new(bar_x, center.y - r * 0.66), Pos2::new(bar_x, center.y + r * 0.66)],
        Stroke::new(1.7_f32, color),
    );
}

pub fn draw_shuffle_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let st = Stroke::new(1.35_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y - r * 0.52),
            Pos2::new(center.x + r, center.y + r * 0.52),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y + r * 0.52),
            Pos2::new(center.x + r, center.y - r * 0.52),
        ],
        st,
    );
}

pub fn draw_repeat_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let rect = Rect::from_center_size(center, Vec2::new(r * 2.0, r * 1.25));
    painter.rect_stroke(rect, Rounding::same(r * 0.6), Stroke::new(1.35_f32, color));
}

pub fn draw_volume_icon(painter: &Painter, center: Pos2, r: f32, muted: bool, color: Color32) {
    let pts = vec![
        Pos2::new(center.x - r * 0.85, center.y - r * 0.34),
        Pos2::new(center.x - r * 0.35, center.y - r * 0.34),
        Pos2::new(center.x + r * 0.15, center.y - r * 0.78),
        Pos2::new(center.x + r * 0.15, center.y + r * 0.78),
        Pos2::new(center.x - r * 0.35, center.y + r * 0.34),
        Pos2::new(center.x - r * 0.85, center.y + r * 0.34),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    if !muted {
        let st = Stroke::new(1.3_f32, color);
        painter.line_segment(
            [
                Pos2::new(center.x + r * 0.50, center.y - r * 0.40),
                Pos2::new(center.x + r * 0.50, center.y + r * 0.40),
            ],
            st,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + r * 0.84, center.y - r * 0.68),
                Pos2::new(center.x + r * 0.84, center.y + r * 0.68),
            ],
            st,
        );
    }
}

pub fn draw_queue_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let st = Stroke::new(1.4_f32, color);
    for i in 0..3 {
        let y = center.y - r * 0.65 + i as f32 * (r * 0.65);
        painter.line_segment(
            [Pos2::new(center.x - r * 0.9, y), Pos2::new(center.x + r * 0.9, y)],
            st,
        );
    }
}

pub fn draw_play_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let pts = vec![
        Pos2::new(center.x - r * 0.48, center.y - r * 0.78),
        Pos2::new(center.x + r * 0.90, center.y),
        Pos2::new(center.x - r * 0.48, center.y + r * 0.78),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

pub fn draw_pause_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let w = (r * 0.40).max(2.0);
    let h = r * 1.44;
    painter.rect_filled(
        Rect::from_center_size(Pos2::new(center.x - r * 0.42, center.y), Vec2::new(w, h)),
        Rounding::same(1.2),
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(Pos2::new(center.x + r * 0.42, center.y), Vec2::new(w, h)),
        Rounding::same(1.2),
        color,
    );
}

/// Borderless minimalist vector icon button — NO grey circle around it when idle!
pub fn bare_icon_button(
    ui: &mut Ui,
    hit_size: f32,
    active: bool,
    accent: Color32,
    draw_fg: impl FnOnce(&Painter, Pos2, Color32),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(hit_size), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            Rounding::same(8.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 9),
        );
    }
    let fg = if active {
        accent
    } else if resp.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    draw_fg(ui.painter(), rect.center(), fg);
    resp
}

/// Ultra-slim iOS / Apple Music progress & volume line (3px hairline, expands to 5px on hover).
pub fn minimal_line_slider(
    ui: &mut Ui,
    value: &mut f32,
    max_val: f32,
    width: f32,
    fill_color: Color32,
) -> Response {
    let safe_max = max_val.max(0.001);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(40.0), 16.0), Sense::click_and_drag());

    if (resp.dragged() || resp.clicked()) && rect.width() > 1.0 {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = t * safe_max;
        }
    }

    let frac = (*value / safe_max).clamp(0.0, 1.0);
    let bar_h = if resp.hovered() || resp.dragged() { 4.8 } else { 3.0 };
    let track_rect = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), bar_h));

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        Rounding::same(99.0),
        Color32::from_rgba_unmultiplied(255, 255, 255, 18),
    );

    if frac > 0.002 {
        let fill_w = (track_rect.width() * frac).max(bar_h);
        let fill_rect = Rect::from_min_size(track_rect.min, Vec2::new(fill_w, bar_h));
        painter.rect_filled(fill_rect, Rounding::same(99.0), fill_color);
    }

    if resp.hovered() || resp.dragged() {
        let knob_x = track_rect.left() + track_rect.width() * frac;
        painter.circle_filled(Pos2::new(knob_x, track_rect.center().y), 4.8, Color32::WHITE);
    }

    resp
}

/// Minimalist borderless source indicator (`● Spotify` / `● YT Music`) — NO bulky grey pill border!
pub fn draw_minimal_provider(ui: &mut Ui, provider: ProviderKind) {
    let dot_col = match provider {
        ProviderKind::Spotify => SPOTIFY_GREEN,
        ProviderKind::YouTubeMusic => YT_CORAL,
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (d, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
        ui.painter().circle_filled(d.center(), 2.6, dot_col);
        ui.label(
            egui::RichText::new(provider.label())
                .font(body_font(11.5))
                .color(TEXT_MUTED),
        );
    });
}

pub fn draw_visualizer(ui: &mut Ui, active: bool, time: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 13.0), Sense::hover());
    let painter = ui.painter();
    for i in 0..3 {
        let phase = time as f32 * 6.0 + i as f32 * 1.2;
        let h = if active {
            3.0 + ((phase.sin() * 0.5 + 0.5) * 9.5)
        } else {
            3.0
        };
        let x = rect.left() + i as f32 * 5.2;
        let bar_rect = Rect::from_min_max(
            Pos2::new(x, rect.bottom() - h),
            Pos2::new(x + 2.6, rect.bottom()),
        );
        painter.rect_filled(bar_rect, Rounding::same(99.0), color);
    }
}

pub fn format_time(secs: f32) -> String {
    let total = secs.max(0.0) as u32;
    format!("{}:{:02}", total / 60, total % 60)
}
