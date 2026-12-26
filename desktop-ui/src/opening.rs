//! The start of the app: the pVault mark fills the window and turns its handle. On a screen that
//! shows the mark, it then shrinks onto that one. On any other screen it opens like a vault door,
//! as it does on papamo.dev/vault (`app/vault/vault-motion.tsx` in the site).
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::Cell, rc::Rc, time::Duration, time::Instant};

const LENGTH: Duration = Duration::from_millis(1900);
const LIME: u32 = 0xb9f241;
const DARK: u32 = 0x10282e;
/// The mark's centre and door width in the icon's own units.
const DOOR: f32 = 182.;
const MARK: (f32, f32, f32) = (64., 54., 1.32);

/// The door's width and the tile's corner radius in the icon, as parts of the tile's side.
const DOOR_IN_TILE: f32 = DOOR / 240.;
const CORNER: f32 = 54. / 240.;
/// When the handle has turned, and the door opens or the mark starts to shrink.
const TURNED: f32 = 0.44;
const LANDED: f32 = 0.86;

/// Where the screen below shows the mark, if it does. The screen sets it in
/// every frame, after `Opening` has taken the value from the frame before.
pub(crate) type Landing = Rc<Cell<Option<Bounds<Pixels>>>>;

/// A point on the door, from its centre, in door widths.
type Spot = (f32, f32);

pub(crate) struct Opening {
    mustache: Rc<Vec<Spot>>,
    landing: Landing,
    /// Settled when the handle has turned, so the ending can't change halfway.
    target: Option<Option<Bounds<Pixels>>>,
    started: Option<Instant>,
    done: bool,
}

impl Opening {
    /// `still` skips the animation, for Settings and for a window that opens by itself at login.
    pub(crate) fn new(landing: Landing, still: bool) -> Self {
        Self {
            mustache: Rc::new(outline(include_str!("../../assets/psms-icon.svg"))),
            landing,
            target: None,
            started: None,
            done: still || reduced_motion(),
        }
    }
}

impl Render for Opening {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Time runs from the first frame, so a slow launch doesn't cut the start.
        let elapsed = self.started.get_or_insert_with(Instant::now).elapsed();
        let p = elapsed.as_secs_f32() / LENGTH.as_secs_f32();
        let mark = self.landing.take();
        if p >= TURNED && self.target.is_none() {
            self.target = Some(mark);
        }
        let target = self.target.flatten();
        self.done |= p >= target.map_or(1., |_| LANDED) || cx.reduce_motion();
        let playing = !self.done;
        if playing {
            window.request_animation_frame();
        }
        let mustache = self.mustache.clone();
        div().when(playing, |cover| {
            cover
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.done = true;
                        cx.notify();
                    }),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| match target {
                            Some(mark) => {
                                Door::landing(p, bounds, mark).paint_shut(&mustache, window)
                            }
                            None => Door::at(p, bounds).paint(&mustache, window),
                        },
                    )
                    .size_full(),
                )
        })
    }
}

/// The door at one moment.
struct Door {
    /// The lime tile the door is set in: the window, until it shrinks.
    bounds: Bounds<Pixels>,
    corner: f32,
    centre: Spot,
    width: f32,
    handle: f32,
    leaf: f32,
}

impl Door {
    fn at(p: f32, bounds: Bounds<Pixels>) -> Self {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let rest = (w * 0.74).min(h * 0.62);
        let burst = between(p, 0.62, 1.);
        let near = mix(rest * 0.4, rest, between(p, 0., 0.26));
        Self {
            bounds,
            corner: 0.,
            centre: (
                f32::from(bounds.origin.x) + w / 2.,
                f32::from(bounds.origin.y) + h / 2.,
            ),
            width: mix(near, w.hypot(h) * 1.1, burst * burst),
            handle: -90. * between(p, 0.24, TURNED),
            leaf: -118. * between(p, TURNED, 0.74),
        }
    }

    /// The shut door on its way from the window to `mark`, turning the handle back.
    fn landing(p: f32, window: Bounds<Pixels>, mark: Bounds<Pixels>) -> Self {
        let full = Self::at(TURNED, window);
        let t = between(p, TURNED, LANDED);
        let slide = |a: Pixels, b: Pixels| px(mix(f32::from(a), f32::from(b), t));
        let middle = mark.center();
        let side = f32::from(mark.size.width);
        Self {
            bounds: Bounds::from_corners(
                point(
                    slide(window.left(), mark.left()),
                    slide(window.top(), mark.top()),
                ),
                point(
                    slide(window.right(), mark.right()),
                    slide(window.bottom(), mark.bottom()),
                ),
            ),
            corner: mix(0., side * CORNER, t),
            centre: (
                mix(full.centre.0, f32::from(middle.x), t),
                mix(full.centre.1, f32::from(middle.y), t),
            ),
            width: mix(full.width, side * DOOR_IN_TILE, t),
            handle: -90. * (1. - t),
            leaf: 0.,
        }
    }

    fn paint_shut(&self, mustache: &[Spot], window: &mut Window) {
        window.paint_quad(gpui_kit::fill(self.bounds, rgb(LIME)).corner_radii(px(self.corner)));
        self.paint_hinges(window);
        self.paint_leaf(mustache, window);
    }

    fn paint(&self, mustache: &[Spot], window: &mut Window) {
        let circle = circle();
        let flat = |spots: &[Spot], scale: f32| -> Vec<Point<Pixels>> {
            spots
                .iter()
                .map(|(x, y)| self.place((x * scale, y * scale)))
                .collect()
        };
        let b = self.bounds;
        let field = [b.origin, b.top_right(), b.bottom_right(), b.bottom_left()];
        // Paths fill even-odd, so the inner circle is a hole that shows the app.
        fill(&[&field, &flat(&circle, 1.)], LIME, window);
        self.paint_hinges(window);
        let rim = 1. + 0.03 * self.leaf / -118.;
        fill(&[&flat(&circle, rim), &flat(&circle, 0.96)], DARK, window);
        self.paint_leaf(mustache, window);
    }

    fn paint_hinges(&self, window: &mut Window) {
        for top in [-0.286, 0.11] {
            let line: Vec<_> = hinge(top).into_iter().map(|s| self.place(s)).collect();
            fill(&[&line], DARK, window);
        }
    }

    fn paint_leaf(&self, mustache: &[Spot], window: &mut Window) {
        let swung = |spots: &[Spot]| -> Vec<Point<Pixels>> {
            spots
                .iter()
                .map(|spot| self.place(self.swing(*spot)))
                .collect()
        };
        fill(&[&swung(&circle())], DARK, window);
        if self.leaf > -90. {
            let turned: Vec<Spot> = mustache.iter().map(|s| rotate(*s, self.handle)).collect();
            fill(&[&swung(&turned)], LIME, window);
        }
    }

    fn place(&self, (x, y): Spot) -> Point<Pixels> {
        point(
            px(self.centre.0 + x * self.width),
            px(self.centre.1 + y * self.width),
        )
    }

    /// Turns the leaf about its left edge, seen from 3.7 door widths away.
    fn swing(&self, (x, y): Spot) -> Spot {
        let angle = self.leaf.to_radians();
        let reach = x + 0.5;
        let closer = 3.7 / (3.7 + reach * angle.sin());
        ((reach * angle.cos() - 0.5) * closer, y * closer)
    }
}

fn circle() -> Vec<Spot> {
    (0..128)
        .map(|i| {
            let turn = i as f32 / 128. * std::f32::consts::TAU;
            (turn.cos() / 2., turn.sin() / 2.)
        })
        .collect()
}

/// One hinge, from its rounded left edge to the rim, so it stays out of the opening.
fn hinge(top: f32) -> Vec<Spot> {
    const LEFT: f32 = -0.527;
    const SIDE: f32 = 0.176;
    const ROUND: f32 = 0.039;
    let corner = |y: f32, from: f32| {
        (0..=6).map(move |i| {
            let (sin, cos) = (from + i as f32 * 15.).to_radians().sin_cos();
            (LEFT + ROUND + ROUND * cos, y + ROUND * sin)
        })
    };
    let rim = (0..=8).map(|i| {
        let y = top + SIDE * i as f32 / 8.;
        (-(0.49_f32.powi(2) - y * y).sqrt(), y)
    });
    corner(top + SIDE - ROUND, 90.)
        .chain(corner(top + ROUND, 180.))
        .chain(rim)
        .collect()
}

fn fill(shapes: &[&[Point<Pixels>]], color: u32, window: &mut Window) {
    let mut path = PathBuilder::fill();
    for shape in shapes {
        path.add_polygon(shape, true);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}

fn rotate((x, y): Spot, degrees: f32) -> Spot {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn between(p: f32, from: f32, to: f32) -> f32 {
    let t = ((p - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The mustache in the icon, as a closed line around the door's centre.
fn outline(svg: &str) -> Vec<Spot> {
    let path = svg.split(" d=\"").nth(1).and_then(|d| d.split('"').next());
    let mut line: Vec<Spot> = vec![];
    for step in path
        .unwrap_or_default()
        .split_inclusive(char::is_alphabetic)
    {
        let numbers: Vec<f32> = step
            .split(|c: char| c.is_whitespace() || c == ',' || c.is_alphabetic())
            .filter_map(|n| n.parse().ok())
            .collect();
        let spots: Vec<Spot> = numbers
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[x, y]| {
                let at = |v: f32, middle: f32| (v - middle) * MARK.2 / DOOR;
                (at(*x, MARK.0), at(*y, MARK.1))
            })
            .collect();
        match (line.last().copied(), spots.as_slice()) {
            (Some(from), [a, b, to]) => {
                line.extend((1..=6).map(|i| curve([from, *a, *b, *to], i as f32 / 6.)));
            }
            _ => line.extend(spots),
        }
    }
    line
}
fn curve(spots: [Spot; 4], t: f32) -> Spot {
    let rest = 1. - t;
    let weights = [
        rest * rest * rest,
        3. * rest * rest * t,
        3. * rest * t * t,
        t * t * t,
    ];
    spots.iter().zip(weights).fold((0., 0.), |sum, (spot, w)| {
        (sum.0 + spot.0 * w, sum.1 + spot.1 * w)
    })
}

/// Whether the system asks apps to avoid motion.
#[cfg(target_os = "macos")]
fn reduced_motion() -> bool {
    use objc2::{class, msg_send, runtime::AnyObject};
    // SAFETY: both are plain AppKit getters, called on the main thread while the window opens.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![workspace, accessibilityDisplayShouldReduceMotion]
    }
}
#[cfg(windows)]
fn reduced_motion() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    const CLIENT_AREA_ANIMATION: u32 = 0x1042;
    let mut animate = 1;
    // SAFETY: this action writes one BOOL to `value`.
    let read = unsafe { SystemParametersInfoW(CLIENT_AREA_ANIMATION, 0, &mut animate, 0) };
    read != 0 && animate == 0
}
#[cfg(not(any(target_os = "macos", windows)))]
fn reduced_motion() -> bool {
    false
}

#[cfg(test)]
mod tests {
    // Not a glob: gpui_kit exports its own `test`.
    use super::{Door, LANDED, TURNED, outline};
    use gpui_kit::{Bounds, point, px, size};

    fn door(p: f32) -> Door {
        Door::at(
            p,
            Bounds::new(point(px(0.), px(0.)), size(px(900.), px(620.))),
        )
    }

    #[test]
    fn mark_fits_inside_the_door() {
        let line = outline(include_str!("../../assets/psms-icon.svg"));
        assert!(line.len() > 400);
        assert!(line.iter().all(|(x, y)| x.hypot(*y) < 0.5));
        let left = line.iter().map(|s| s.0).fold(0., f32::min);
        let right = line.iter().map(|s| s.0).fold(0., f32::max);
        assert!((left + right).abs() < 0.02 && right > 0.3);
    }

    #[test]
    fn door_starts_shut_and_ends_past_the_window_corners() {
        let start = door(0.);
        assert_eq!((start.handle, start.leaf), (0., 0.));
        let (x, y) = start.swing((0.2, 0.1));
        assert!((x - 0.2).abs() < 1e-5 && (y - 0.1).abs() < 1e-5);
        let end = door(1.);
        assert_eq!((end.handle, end.leaf), (-90., -118.));
        assert!(end.width > 900_f32.hypot(620.));
    }

    #[test]
    fn shut_door_shrinks_from_the_window_onto_the_mark() {
        let window = Bounds::new(point(px(0.), px(0.)), size(px(900.), px(620.)));
        let mark = Bounds::new(point(px(16.), px(8.)), size(px(26.), px(26.)));
        let start = Door::landing(TURNED, window, mark);
        assert_eq!((start.bounds, start.corner), (window, 0.));
        assert_eq!(
            (start.width, start.handle),
            (door(TURNED).width, door(TURNED).handle)
        );
        let end = Door::landing(LANDED, window, mark);
        assert_eq!((end.bounds, end.centre, end.handle), (mark, (29., 21.), 0.));
        assert!((end.width - 26. * 182. / 240.).abs() < 1e-3);
    }
}
