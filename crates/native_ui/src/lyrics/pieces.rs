//! Timed pieces of the shared shaped line, composited from its cached bitmap.

use super::*;
use crate::LyricLine;

struct Piece {
    clip: D2D_RECT_F,
    start: f32,
    word: usize,
    slivers: Option<[ID2D1Geometry; 3]>,
}

pub(in crate::lyrics) struct Pieces {
    parts: Vec<Piece>,
    style: LyricsStyle,
    size: f32,
    duration: f32,
    end: f32,
    code: Option<(D2D_RECT_F, ID2D1SolidColorBrush)>,
    tint: Option<Baked>,
}

impl Pieces {
    pub(super) fn prepare(
        painter: &Painter,
        layout: &IDWriteTextLayout,
        line: &LyricLine,
        (duration, rate): (f32, f32),
        bounds: D2D_RECT_F,
        (look, scale): (&LyricsLook, f32),
    ) -> Result<Option<Self>> {
        let text: Vec<u16> = line.text.encode_utf16().collect();
        // Keep the amount of per-frame compositing bounded for exceptionally long lines.
        if text.len() > 256 {
            return Ok(None);
        }
        let words = stars::timings(line, duration, rate);
        let (lead, animation_ms) = match look.style {
            LyricsStyle::Rain => (480.0, 620.0),
            LyricsStyle::Shards => (400.0, 520.0),
            LyricsStyle::Code => (120.0, 420.0),
            LyricsStyle::Melt => (220.0, 460.0),
            _ => return Ok(None),
        };
        let mut units = line
            .text
            .chars()
            .flat_map(|ch| std::iter::repeat_n(ch.is_whitespace(), ch.len_utf16()))
            .enumerate()
            .filter_map(|(i, space)| (!space).then_some(i));
        let mut cue = vec![None; text.len()];
        for (word, timing) in words.iter().enumerate() {
            let len = timing
                .text
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(char::len_utf16)
                .sum::<usize>();
            for (i, offset) in units.by_ref().take(len).enumerate() {
                let stagger = if look.style == LyricsStyle::Rain {
                    0.0
                } else {
                    (timing.dur * 0.7 / len as f32).min(36.0) * i as f32
                };
                cue[offset] = Some((word, timing.start + stagger - lead));
            }
        }
        let mut clusters = vec![DWRITE_CLUSTER_METRICS::default(); text.len()];
        let mut count = 0;
        unsafe { layout.GetClusterMetrics(Some(&mut clusters), &mut count)? };
        let mut offset = 0;
        let mut parts: Vec<Piece> = Vec::new();
        for cluster in &clusters[..count as usize] {
            let start = offset;
            offset += usize::from(cluster.length);
            let Some((word, start_ms)) = cue[start..offset].iter().flatten().next().copied() else {
                continue;
            };
            let mut hit = [DWRITE_HIT_TEST_METRICS::default(); 4];
            let mut count = 0;
            unsafe {
                layout.HitTestTextRange(
                    start as u32,
                    cluster.length.into(),
                    bounds.left,
                    bounds.top,
                    Some(&mut hit),
                    &mut count,
                )?;
            }
            for m in &hit[..count as usize] {
                if m.width <= 0.0 || m.height <= 0.0 {
                    continue;
                }
                let clip = rect(m.left, m.top, m.width, m.height);
                if look.style == LyricsStyle::Rain
                    && let Some(prev) = parts.last_mut()
                    && prev.word == word
                    && prev.clip.top == clip.top
                    && ((prev.clip.right - clip.left).abs() < 1.0
                        || (clip.right - prev.clip.left).abs() < 1.0)
                {
                    prev.clip.left = prev.clip.left.min(clip.left);
                    prev.clip.right = prev.clip.right.max(clip.right);
                } else {
                    parts.push(Piece {
                        clip,
                        start: start_ms,
                        word,
                        slivers: if look.style == LyricsStyle::Shards {
                            Some([
                                sliver(painter, clip, (0.0, 0.0), (0.48, 0.30))?,
                                sliver(painter, clip, (0.48, 0.30), (0.74, 0.66))?,
                                sliver(painter, clip, (0.74, 0.66), (1.0, 1.0))?,
                            ])
                        } else {
                            None
                        },
                    });
                }
            }
        }
        if parts.is_empty() {
            return Ok(None);
        }
        let end = parts
            .iter()
            .map(|piece| piece.start)
            .fold(f32::NEG_INFINITY, f32::max)
            + animation_ms;
        let [primary, secondary] = look.colors;
        let code = if look.style == LyricsStyle::Code {
            let mut outer = parts[0].clip;
            for p in &parts[1..] {
                outer.left = outer.left.min(p.clip.left);
                outer.top = outer.top.min(p.clip.top);
                outer.right = outer.right.max(p.clip.right);
                outer.bottom = outer.bottom.max(p.clip.bottom);
            }
            let yellow: [u8; 3] = [255, 210, 61];
            let color = std::array::from_fn(|i| {
                (0.55 * f32::from(primary[i]) + 0.45 * f32::from(yellow[i])).round() as u8
            });
            let brush = unsafe {
                painter
                    .gpu
                    .ctx
                    .CreateSolidColorBrush(&rgb(color, 1.0), None)?
            };
            Some((outer, brush))
        } else {
            None
        };
        let tint = if look.style == LyricsStyle::Melt {
            let color =
                std::array::from_fn(|i| (0.6 * f32::from(primary[i]) + 0.4 * 255.0).round() as u8);
            Some(painter.bake(
                layout,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                &[(1.0, 8.0, rgb(secondary, 0.8))],
                Some(rgb(color, 1.0)),
                scale,
            )?)
        } else {
            None
        };
        Ok(Some(Self {
            parts,
            style: look.style,
            size: look.size,
            duration: animation_ms,
            end,
            code,
            tint,
        }))
    }

    pub(super) fn settled(&self, elapsed: f32) -> bool {
        elapsed >= self.end
    }

    pub(in crate::lyrics) fn frame_in(&self, elapsed: f32) -> Option<f32> {
        self.parts
            .iter()
            .filter(|piece| elapsed < piece.start + self.duration)
            .map(|piece| (piece.start - elapsed).max(0.0))
            .reduce(f32::min)
    }

    pub(super) fn decorate(&self, ctx: &ID2D1DeviceContext5) {
        let Some((bounds, brush)) = &self.code else {
            return;
        };
        unsafe {
            brush.SetOpacity(0.8);
            let pad = self.size * 0.22;
            let arm = self.size * 0.24;
            let weight = (self.size * 0.045).max(1.0);
            for (x, dx) in [(bounds.left - pad, arm), (bounds.right + pad, -arm)] {
                for (y, dy) in [(bounds.top - pad, arm), (bounds.bottom + pad, -arm)] {
                    let origin = Vector2 { X: x, Y: y };
                    ctx.DrawLine(origin, Vector2 { X: x + dx, Y: y }, brush, weight, None);
                    ctx.DrawLine(origin, Vector2 { X: x, Y: y + dy }, brush, weight, None);
                }
            }
        }
    }

    pub(super) fn paint(&self, ctx: &ID2D1DeviceContext5, pair: &Pair, dy: f32, elapsed: f32) {
        let progress = |p: &Piece| ((elapsed - p.start) / self.duration).clamp(0.0, 1.0);
        let glow = self.parts.iter().map(progress).sum::<f32>() / self.parts.len() as f32;
        unsafe {
            if let Some(bitmap) = &pair.now_glow {
                draw_baked(ctx, bitmap, glow * glow, None);
            }
            for p in &self.parts {
                let t = progress(p);
                if let Some((_, brush)) = &self.code
                    && t < 0.56
                {
                    ctx.SetTransform(&translation(0.0, dy));
                    let fade = (1.0 - t / 0.56).powi(2);
                    let center = Vector2 {
                        X: (p.clip.left + p.clip.right) / 2.0,
                        Y: p.clip.top + (p.clip.bottom - p.clip.top) * 0.58,
                    };
                    let radius = ((p.clip.right - p.clip.left) * 0.24).min(self.size * 0.12)
                        * (0.2 + 0.8 * fade);
                    for (spread, opacity) in [(1.8, 0.12), (1.3, 0.20), (1.0, 0.92)] {
                        brush.SetOpacity(opacity * fade);
                        ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: center,
                                radiusX: spread * radius,
                                radiusY: spread * radius,
                            },
                            brush,
                        );
                    }
                }
                if elapsed < p.start {
                    continue;
                }
                if t >= 1.0 {
                    ctx.SetTransform(&translation(0.0, dy));
                    draw_baked(ctx, &pair.now_text, 1.0, Some(p.clip));
                    continue;
                }
                let sign = if p.word % 2 == 0 { 1.0 } else { -1.0 };
                let opacity = (t * 3.2).min(1.0);
                if self.style == LyricsStyle::Rain {
                    let fall = (t / 0.78).min(1.0);
                    let bounce = ((t - 0.78) / 0.22).clamp(0.0, 1.0);
                    let shift = -self.size
                        * (1.7 * (1.0 - fall * fall) + 0.13 * 4.0 * bounce * (1.0 - bounce));
                    ctx.SetTransform(&translation(sign * shift * 0.16, dy + shift));
                    draw_baked(ctx, &pair.now_text, opacity, Some(p.clip));
                } else if self.style == LyricsStyle::Code {
                    let amount = 0.54 + 0.46 * cubic_out(t);
                    let center_x = (p.clip.left + p.clip.right) / 2.0;
                    let center_y = (p.clip.top + p.clip.bottom) / 2.0;
                    let mut transform =
                        translation(center_x * (1.0 - amount), dy + center_y * (1.0 - amount));
                    transform.M11 = amount;
                    transform.M22 = amount;
                    ctx.SetTransform(&transform);
                    draw_baked(ctx, &pair.now_text, cubic_out(t), Some(p.clip));
                } else if let Some(tint) = &self.tint {
                    let wet = 1.0 - t;
                    let mut clip = p.clip;
                    clip.right = clip.left + (clip.right - clip.left) * cubic_out(t);
                    ctx.SetTransform(&translation(
                        -self.size * 0.24 * wet,
                        dy + self.size * 0.07 * wet,
                    ));
                    draw_baked(ctx, tint, wet * opacity, Some(clip));
                    ctx.SetTransform(&translation(0.0, dy));
                    draw_baked(ctx, &pair.now_text, cubic_out(t), Some(clip));
                } else if let Some(slivers) = &p.slivers {
                    let scatter = 1.0 - cubic_out(t);
                    for (mask, (dx, lift)) in
                        slivers
                            .iter()
                            .zip([(-0.75, -0.60), (0.78, 0.17), (-0.38, 0.76)])
                    {
                        ctx.SetTransform(&translation(
                            sign * dx * self.size * scatter,
                            dy + lift * self.size * scatter,
                        ));
                        let mut parameters = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: p.clip,
                            geometricMask: ManuallyDrop::new(Some(mask.clone())),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translation(0.0, 0.0),
                            opacity,
                            opacityBrush: ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        ctx.PushLayer(&parameters, None);
                        ManuallyDrop::drop(&mut parameters.geometricMask);
                        draw_baked(ctx, &pair.now_text, 1.0, Some(p.clip));
                        ctx.PopLayer();
                    }
                }
            }
        }
    }
}

fn sliver(
    painter: &Painter,
    bounds: D2D_RECT_F,
    top: (f32, f32),
    bottom: (f32, f32),
) -> Result<ID2D1Geometry> {
    let point = |x, fraction| Vector2 {
        X: x,
        Y: bounds.top + (bounds.bottom - bounds.top) * fraction,
    };
    unsafe {
        let path = ID2D1Factory::CreatePathGeometry(&painter.gpu.factory)?;
        let sink = path.Open()?;
        sink.BeginFigure(point(bounds.left, top.0), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&[
            point(bounds.right, top.1),
            point(bounds.right, bottom.1),
            point(bounds.left, bottom.0),
        ]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        path.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_sleep_between_cues_and_settle_at_the_end() {
        let pieces = Pieces {
            parts: vec![Piece {
                clip: rect(0.0, 0.0, 1.0, 1.0),
                start: 600.0,
                word: 0,
                slivers: None,
            }],
            style: LyricsStyle::Shards,
            size: 50.0,
            duration: 360.0,
            end: 960.0,
            code: None,
            tint: None,
        };
        assert_eq!(pieces.frame_in(100.0), Some(500.0));
        assert_eq!(pieces.frame_in(601.0), Some(0.0));
        assert!(pieces.settled(960.0));
        assert_eq!(pieces.frame_in(960.0), None);
    }
}
