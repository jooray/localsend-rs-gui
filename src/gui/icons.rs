//! Small line icons drawn on a canvas, so there is no icon font or SVG
//! renderer to ship.

use iced::mouse;
use iced::widget::canvas::{self, path, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Length, Point, Rectangle, Renderer, Size, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Phone,
    Laptop,
    Desktop,
    Web,
    Headless,
    Server,
    ArrowUp,
    ArrowDown,
    Folder,
    File,
    Text,
    Check,
    Cross,
    Refresh,
    Gear,
    Plus,
}

struct Glyph {
    icon: Icon,
    color: Color,
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let s = bounds.width.min(bounds.height);
        let u = s / 24.0; // the icons are designed on a 24 x 24 grid
        let stroke = Stroke::default()
            .with_color(self.color)
            .with_width((1.7 * u).max(1.2))
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);
        let p = |x: f32, y: f32| Point::new(x * u, y * u);
        let rect = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            Path::rounded_rectangle(p(x, y), Size::new(w * u, h * u), (r * u).into())
        };
        let line = |a: Point, b: Point| Path::line(a, b);
        let poly = |pts: &[(f32, f32)]| {
            Path::new(|b: &mut path::Builder| {
                b.move_to(p(pts[0].0, pts[0].1));
                for &(x, y) in &pts[1..] {
                    b.line_to(p(x, y));
                }
            })
        };
        let mut draw = |path: &Path| frame.stroke(path, stroke);
        match self.icon {
            Icon::Phone => {
                draw(&rect(7.0, 2.5, 10.0, 19.0, 2.5));
                draw(&line(p(10.5, 18.5), p(13.5, 18.5)));
            }
            Icon::Laptop => {
                draw(&rect(4.5, 5.0, 15.0, 10.0, 1.8));
                draw(&line(p(2.5, 19.0), p(21.5, 19.0)));
            }
            Icon::Desktop => {
                draw(&rect(3.0, 4.0, 18.0, 12.0, 1.8));
                draw(&line(p(12.0, 16.0), p(12.0, 20.0)));
                draw(&line(p(8.0, 20.0), p(16.0, 20.0)));
            }
            Icon::Web => {
                draw(&Path::circle(p(12.0, 12.0), 9.0 * u));
                draw(&line(p(3.0, 12.0), p(21.0, 12.0)));
                draw(&Path::new(|b| {
                    b.move_to(p(12.0, 3.0));
                    b.bezier_curve_to(p(7.0, 8.0), p(7.0, 16.0), p(12.0, 21.0));
                    b.bezier_curve_to(p(17.0, 16.0), p(17.0, 8.0), p(12.0, 3.0));
                }));
            }
            Icon::Headless => {
                draw(&rect(3.0, 4.5, 18.0, 15.0, 2.0));
                draw(&poly(&[(7.5, 9.5), (10.5, 12.0), (7.5, 14.5)]));
                draw(&line(p(12.5, 14.5), p(16.5, 14.5)));
            }
            Icon::Server => {
                draw(&rect(3.5, 3.5, 17.0, 7.0, 2.0));
                draw(&rect(3.5, 13.5, 17.0, 7.0, 2.0));
                draw(&line(p(7.5, 7.0), p(7.6, 7.0)));
                draw(&line(p(7.5, 17.0), p(7.6, 17.0)));
            }
            Icon::ArrowUp => {
                draw(&line(p(12.0, 20.0), p(12.0, 5.0)));
                draw(&poly(&[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)]));
            }
            Icon::ArrowDown => {
                draw(&line(p(12.0, 4.0), p(12.0, 19.0)));
                draw(&poly(&[(6.0, 13.0), (12.0, 19.0), (18.0, 13.0)]));
            }
            Icon::Folder => {
                draw(&poly(&[(3.0, 7.0), (3.0, 18.5), (21.0, 18.5), (21.0, 8.5), (11.5, 8.5), (9.5, 5.5), (3.0, 5.5), (3.0, 7.0)]));
            }
            Icon::File => {
                draw(&poly(&[(6.0, 3.0), (14.0, 3.0), (19.0, 8.0), (19.0, 21.0), (6.0, 21.0), (6.0, 3.0)]));
                draw(&poly(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)]));
            }
            Icon::Text => {
                draw(&line(p(4.0, 6.0), p(20.0, 6.0)));
                draw(&line(p(4.0, 12.0), p(20.0, 12.0)));
                draw(&line(p(4.0, 18.0), p(13.0, 18.0)));
            }
            Icon::Check => {
                draw(&poly(&[(4.5, 12.5), (10.0, 18.0), (19.5, 6.5)]));
            }
            Icon::Cross => {
                draw(&line(p(6.0, 6.0), p(18.0, 18.0)));
                draw(&line(p(18.0, 6.0), p(6.0, 18.0)));
            }
            Icon::Plus => {
                draw(&line(p(12.0, 5.0), p(12.0, 19.0)));
                draw(&line(p(5.0, 12.0), p(19.0, 12.0)));
            }
            Icon::Refresh => {
                draw(&Path::new(|b| {
                    b.move_to(p(19.5, 12.0));
                    b.arc(canvas::path::Arc { center: p(12.0, 12.0), radius: 7.5 * u, start_angle: iced::Radians(0.0), end_angle: iced::Radians(4.9) });
                }));
                draw(&poly(&[(19.5, 5.0), (19.5, 12.0), (12.5, 12.0)]));
            }
            Icon::Gear => {
                draw(&Path::circle(p(12.0, 12.0), 3.2 * u));
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    let (sin, cos) = a.sin_cos();
                    draw(&line(p(12.0 + 6.6 * cos, 12.0 + 6.6 * sin), p(12.0 + 9.2 * cos, 12.0 + 9.2 * sin)));
                }
                draw(&Path::circle(p(12.0, 12.0), 6.6 * u));
            }
        }
        vec![frame.into_geometry()]
    }
}

pub fn icon<'a, M: 'a>(icon: Icon, size: f32, color: Color) -> iced::Element<'a, M> {
    iced::widget::canvas(Glyph { icon, color }).width(Length::Fixed(size)).height(Length::Fixed(size)).into()
}
