//! The path a view takes from one window to another: out while it travels, and in at the end, so
//! that the most stays in sight on the way.
//!
//! Jarke J. van Wijk and Wim A. A. Nuij, "Smooth and efficient zooming and panning" (IEEE InfoVis
//! 2003), with log(√(b² + 1) − b) written as −asinh(b), which stays accurate across the 10⁷ of
//! zoom a Newton iteration covers.
//!
//! A window here is its center and its width, in world units. A figure has one scale for both
//! axes, so those are the proportions it's drawn in, which is where a path has to be worked out:
//! in units stretched one way, it travels too far that way.

/// A window: its center, and how wide it is.
pub type Window = [f64; 3];

/// How much zooming is traded for travel, the paper's ρ: √2 is what its readers preferred.
const RHO: f64 = std::f64::consts::SQRT_2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Path {
    from: Window,
    to: Window,
    /// The distance between the centers, or nothing when they're the same and it only zooms.
    travel: Option<Travel>,
    /// How long the path is, in the paper's units: what a reader perceives as its length.
    pub length: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Travel {
    distance: f64,
    r0: f64,
    /// The path's length with its sign: it's run from `r0` over this.
    run: f64,
}

impl Path {
    pub fn new(from: Window, to: Window) -> Path {
        let [x0, y0, w0] = from;
        let [x1, y1, w1] = to;
        let d2 = (x1 - x0).powi(2) + (y1 - y0).powi(2);
        // The same center, as near as a width can tell: it only zooms.
        if d2 < 1e-24 * w0.max(w1).powi(2) {
            return Path {
                from,
                to,
                travel: None,
                length: (w1 / w0).ln().abs() / RHO,
            };
        }
        let distance = d2.sqrt();
        let (rho2, rho4) = (RHO * RHO, RHO.powi(4));
        let b0 = (w1 * w1 - w0 * w0 + rho4 * d2) / (2.0 * w0 * rho2 * distance);
        let b1 = (w1 * w1 - w0 * w0 - rho4 * d2) / (2.0 * w1 * rho2 * distance);
        let (r0, r1) = (-b0.asinh(), -b1.asinh());
        let run = (r1 - r0) / RHO;
        Path {
            from,
            to,
            travel: Some(Travel { distance, r0, run }),
            length: run,
        }
    }

    /// The window `u` of the way along, from 0 to 1. Its ends are the windows it was made from,
    /// exactly.
    pub fn at(&self, u: f64) -> Window {
        if u <= 0.0 {
            return self.from;
        }
        if u >= 1.0 {
            return self.to;
        }
        let [x0, y0, w0] = self.from;
        let [x1, y1, w1] = self.to;
        let Some(Travel { distance, r0, run }) = self.travel else {
            return [
                x0 + u * (x1 - x0),
                y0 + u * (y1 - y0),
                w0 * (u * (w1 / w0).ln()).exp(),
            ];
        };
        let r = RHO * u * run + r0;
        // How far along the line between the centers, as a part of it.
        let along = w0 / (RHO * RHO * distance) * (r0.cosh() * r.tanh() - r0.sinh());
        [
            x0 + along * (x1 - x0),
            y0 + along * (y1 - y0),
            w0 * r0.cosh() / r.cosh(),
        ]
    }

    /// Whether it ends wider than it starts: out, to more of the plane.
    pub fn out(&self) -> bool {
        self.to[2] > self.from[2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far apart two windows are, in widths of the narrower: what a reader would see.
    fn apart(a: Window, b: Window) -> f64 {
        let w = a[2].min(b[2]);
        ((a[0] - b[0]).hypot(a[1] - b[1]) / w).max((a[2] / b[2]).ln().abs())
    }

    /// A Newton step's worth: from the whole picture to a ten-millionth of it, off center.
    const WIDE: Window = [0.0, 1.0, 0.25];
    const DEEP: Window = [-0.000184542, 1.045024319, 2.5e-8];

    #[test]
    fn a_path_ends_where_it_was_asked_to() {
        for (a, b) in [(WIDE, DEEP), (DEEP, WIDE), (WIDE, [3.0, -2.0, 0.25])] {
            let path = Path::new(a, b);
            assert_eq!((path.at(0.0), path.at(1.0)), (a, b));
            // And it gets there: just short of an end is just short of that window.
            assert!(apart(path.at(1e-9), a) < 1e-6, "{:?}", path.at(1e-9));
            assert!(
                apart(path.at(1.0 - 1e-9), b) < 1e-6,
                "{:?}",
                path.at(1.0 - 1e-9)
            );
        }
    }

    #[test]
    fn a_path_back_is_the_path_there_run_backwards() {
        for (a, b) in [
            (WIDE, DEEP),
            (WIDE, [3.0, -2.0, 0.25]),
            (WIDE, [0.1, 1.0, 4.0]),
        ] {
            let (there, back) = (Path::new(a, b), Path::new(b, a));
            assert!((there.length - back.length).abs() < 1e-9 * there.length);
            for i in 0..=100 {
                let u = i as f64 / 100.0;
                let gap = apart(there.at(u), back.at(1.0 - u));
                assert!(gap < 1e-8, "{u}: {gap}");
            }
        }
    }

    #[test]
    fn a_path_between_two_places_pulls_back_on_the_way() {
        // Two windows of one size, twelve widths apart: the middle is wider than either, and
        // halfway between them.
        let path = Path::new([0.0, 0.0, 1.0], [12.0, 0.0, 1.0]);
        let middle = path.at(0.5);
        assert!(middle[2] > 5.0, "{middle:?}");
        assert!((middle[0] - 6.0).abs() < 1e-9 && middle[1] == 0.0);
        // It never leaves the line between them, or passes an end.
        for i in 0..=50 {
            let [x, y, _] = path.at(i as f64 / 50.0);
            assert!((-1e-12..=12.0 + 1e-12).contains(&x) && y == 0.0);
        }
        // And it's the paper's: where the two are near enough, it doesn't pull back at all.
        let near = Path::new([0.0, 0.0, 1.0], [0.1, 0.0, 1.0]);
        assert!(near.at(0.5)[2] < 1.01);
    }

    #[test]
    fn a_path_with_one_center_only_zooms_evenly() {
        let path = Path::new([2.0, 3.0, 8.0], [2.0, 3.0, 0.5]);
        let [x, y, w] = path.at(0.5);
        assert_eq!((x, y), (2.0, 3.0));
        // Halfway is halfway in the ratio, which is what an even zoom is.
        assert!((w - 2.0).abs() < 1e-12);
        assert!((path.length - 16.0_f64.ln() / RHO).abs() < 1e-12);
        assert!(!path.out() && Path::new([2.0, 3.0, 0.5], [2.0, 3.0, 8.0]).out());
    }

    #[test]
    fn a_deep_zoom_keeps_its_end_in_sight() {
        // Going in, where it's headed is in the window the whole way.
        let path = Path::new(WIDE, DEEP);
        for i in 0..=200 {
            let [x, y, w] = path.at(i as f64 / 200.0);
            assert!((x - DEEP[0]).abs() < w / 2.0 && (y - DEEP[1]).abs() < w / 2.0);
        }
        // A length of about nine: at the site's 260 ms a unit, its 2.2 s cap.
        assert!((8.0..13.0).contains(&path.length), "{}", path.length);
    }
}
