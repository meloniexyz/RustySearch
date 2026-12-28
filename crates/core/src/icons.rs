//! Small line icons, drawn directly so that no icon font has to be loaded.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Star,
    StarFilled,
    Gear,
    Sidebar,
    Moon,
    Sound,
    Muted,
    Folder,
    Article,
    Minimize,
    Maximize,
    Restore,
}

impl Icon {
    /// Draws the icon centred in `rect`, on a 16 by 16 grid.
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let stroke = Stroke::new(1.5_f32, color);
        let origin = rect.center() - vec2(8.0, 8.0);
        let at = |x: f32, y: f32| pos2(origin.x + x, origin.y + y);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| at(x, y)).collect();
            painter.add(Shape::line(points, stroke));
        };
        match self {
            Self::Back => {
                line(&[(13.0, 8.0), (3.5, 8.0)]);
                line(&[(7.5, 3.5), (3.0, 8.0), (7.5, 12.5)]);
            }
            Self::Forward => {
                line(&[(3.0, 8.0), (12.5, 8.0)]);
                line(&[(8.5, 3.5), (13.0, 8.0), (8.5, 12.5)]);
            }
            Self::Reload => {
                painter.add(Shape::line(arc(at(8.0, 8.0), 5.0, -20.0, -310.0), stroke));
                line(&[(13.0, 2.5), (13.0, 6.3), (9.2, 6.3)]);
            }
            Self::Close => {
                line(&[(4.5, 4.5), (11.5, 11.5)]);
                line(&[(11.5, 4.5), (4.5, 11.5)]);
            }
            Self::Plus => {
                line(&[(8.0, 3.0), (8.0, 13.0)]);
                line(&[(3.0, 8.0), (13.0, 8.0)]);
            }
            Self::Star => {
                painter.add(Shape::closed_line(star(at(8.0, 8.5)), stroke));
            }
            Self::StarFilled => {
                // A star is not convex, so it is filled as five kites around its centre.
                let center = at(8.0, 8.5);
                let points = star(center);
                for tip in (0..10).step_by(2) {
                    let kite = vec![center, points[(tip + 9) % 10], points[tip], points[tip + 1]];
                    painter.add(Shape::convex_polygon(kite, color, Stroke::NONE));
                }
                painter.add(Shape::closed_line(points, stroke));
            }
            Self::Gear => {
                painter.circle_stroke(at(8.0, 8.0), 2.0, stroke);
                painter.circle_stroke(at(8.0, 8.0), 4.8, stroke);
                for step in 0..8 {
                    let direction = egui::Vec2::angled(step as f32 * std::f32::consts::FRAC_PI_4);
                    let center = at(8.0, 8.0);
                    painter
                        .line_segment([center + direction * 4.8, center + direction * 7.0], stroke);
                }
            }
            Self::Sidebar => {
                let frame = Rect::from_min_max(at(2.0, 3.0), at(14.0, 13.0));
                painter.rect_stroke(frame, 2.0, stroke, egui::StrokeKind::Middle);
                line(&[(6.5, 3.0), (6.5, 13.0)]);
            }
            Self::Moon => {
                let mut points = arc(at(8.0, 8.0), 5.0, -60.0, -300.0);
                points.extend(arc(at(10.8, 8.0), 4.45, 103.0, 257.0));
                painter.add(Shape::closed_line(points, stroke));
            }
            Self::Minimize => line(&[(3.5, 8.0), (12.5, 8.0)]),
            Self::Maximize => {
                line(&[
                    (3.5, 3.5),
                    (12.5, 3.5),
                    (12.5, 12.5),
                    (3.5, 12.5),
                    (3.5, 3.5),
                ]);
            }
            Self::Restore => {
                line(&[
                    (3.5, 5.5),
                    (10.5, 5.5),
                    (10.5, 12.5),
                    (3.5, 12.5),
                    (3.5, 5.5),
                ]);
                line(&[(5.5, 3.5), (12.5, 3.5), (12.5, 10.5)]);
            }
            Self::Article => {
                line(&[(3.0, 3.5), (13.0, 3.5)]);
                line(&[(3.0, 6.5), (13.0, 6.5)]);
                line(&[(3.0, 9.5), (13.0, 9.5)]);
                line(&[(3.0, 12.5), (9.0, 12.5)]);
            }
            Self::Folder => {
                line(&[
                    (2.0, 12.5),
                    (2.0, 3.5),
                    (6.0, 3.5),
                    (7.5, 5.5),
                    (14.0, 5.5),
                    (14.0, 12.5),
                    (2.0, 12.5),
                ]);
            }
            Self::Sound | Self::Muted => {
                line(&[
                    (3.0, 6.3),
                    (5.0, 6.3),
                    (8.0, 3.5),
                    (8.0, 12.5),
                    (5.0, 9.7),
                    (3.0, 9.7),
                    (3.0, 6.3),
                ]);
                if self == Self::Muted {
                    line(&[(10.5, 6.0), (14.5, 10.0)]);
                    line(&[(14.5, 6.0), (10.5, 10.0)]);
                } else {
                    painter.add(Shape::line(arc(at(8.0, 8.0), 4.5, -45.0, 45.0), stroke));
                }
            }
        }
    }
}

/// Points along a circle, in degrees clockwise from the right.
fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    const STEPS: usize = 20;
    (0..=STEPS)
        .map(|step| {
            let angle = from + (to - from) * step as f32 / STEPS as f32;
            center + egui::Vec2::angled(angle.to_radians()) * radius
        })
        .collect()
}

fn star(center: Pos2) -> Vec<Pos2> {
    (0..10)
        .map(|point| {
            let radius = if point % 2 == 0 { 6.0 } else { 2.6 };
            let angle = -90.0 + point as f32 * 36.0;
            center + egui::Vec2::angled(f32::to_radians(angle)) * radius
        })
        .collect()
}
