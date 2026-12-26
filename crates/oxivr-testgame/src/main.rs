//! A small LibOVR game that checks the library it gets and writes a report.
//!
//! It knows only LibOVR. It does not know which library answers, or which runtime is behind it.

// The parts without Windows calls are also built for the unit tests on other systems.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod d3d11;
#[cfg(windows)]
mod libovr;
#[cfg(any(windows, test))]
mod report;
#[cfg(windows)]
mod scene;

#[cfg(windows)]
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let code = match options::parse(&arguments) {
        Ok(options) if options.mode == options::Mode::ProbeGpu => d3d11::probe(),
        Ok(options) => play(&options, &arguments),
        Err(text) => {
            eprintln!("oxivr-testgame: {text}");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {}

/// Runs a suite or the scene. Exit code: 0 no failure, 1 failures, 2 could not start.
#[cfg(windows)]
fn play(options: &options::Options, arguments: &[String]) -> i32 {
    let mut report = report::Report::new(arguments, options.minor);
    let started = match libovr::open(options.check_signature, &mut report) {
        Some(library) => {
            match options.mode {
                options::Mode::Suite(suite) => checks::run(suite, options, &library, &mut report),
                _ => scene::run(library.api, options.minor, &mut report),
            }
            true
        }
        None => false,
    };
    if let Err(e) = report.write(options.report.as_deref()) {
        eprintln!("oxivr-testgame: cannot write the report: {e}");
        return 2;
    }
    match (started, report.failures) {
        (false, _) => 2,
        (true, 0) => 0,
        (true, _) => 1,
    }
}

#[cfg(any(windows, test))]
mod options {
    use std::path::PathBuf;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Suite {
        Load,
        Core,
        StaleIndex,
        VisibleGated,
        AlwaysSending,
        NoHeadset,
        Follow,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Mode {
        Suite(Suite),
        Scene,
        ProbeGpu,
    }

    #[derive(Debug, PartialEq)]
    pub struct Options {
        pub mode: Mode,
        pub minor: u32,
        /// Without it the report goes to stdout.
        pub report: Option<PathBuf>,
        /// Time limit of the suites that run until `ShouldQuit`.
        pub seconds: u64,
        pub check_signature: bool,
    }

    pub fn parse(arguments: &[String]) -> Result<Options, String> {
        let (mut auto, mut scene, mut probe_gpu) = (false, false, false);
        let mut suite = None;
        let mut options = Options {
            mode: Mode::Scene,
            minor: 64,
            report: None,
            seconds: 10,
            check_signature: false,
        };
        let mut rest = arguments.iter();
        while let Some(name) = rest.next() {
            // The next argument is the value, also when it starts with `-`.
            let mut value = || rest.next().ok_or_else(|| format!("{name} needs a value"));
            match name.as_str() {
                "--auto" => auto = true,
                "--scene" => scene = true,
                "--probe-gpu" => probe_gpu = true,
                "--check-signature" => options.check_signature = true,
                "--suite" => suite = Some(parse_suite(value()?)?),
                "--minor" => options.minor = number(name, value()?)?,
                "--seconds" => options.seconds = number(name, value()?)?,
                "--report" => options.report = Some(value()?.into()),
                // No effect: the text only appears in `arguments` of the report.
                "--echo" => {
                    value()?;
                }
                _ => return Err(format!("unknown option {name}")),
            }
        }
        options.mode = match (auto, scene, probe_gpu, suite) {
            (true, false, false, Some(suite)) => Mode::Suite(suite),
            (false, true, false, None) => Mode::Scene,
            (false, false, true, None) => Mode::ProbeGpu,
            _ => return Err("use --auto --suite <name>, --scene or --probe-gpu".into()),
        };
        if options.mode == Mode::Suite(Suite::Follow) && options.report.is_none() {
            return Err("the suite follow needs --report".into());
        }
        Ok(options)
    }

    fn parse_suite(name: &str) -> Result<Suite, String> {
        Ok(match name {
            "load" => Suite::Load,
            "core" => Suite::Core,
            "stale-index" => Suite::StaleIndex,
            "visible-gated" => Suite::VisibleGated,
            "always-sending" => Suite::AlwaysSending,
            "no-headset" => Suite::NoHeadset,
            "follow" => Suite::Follow,
            _ => return Err(format!("unknown suite {name}")),
        })
    }

    fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T, String> {
        value
            .parse()
            .map_err(|_| format!("{name} needs a number, not {value}"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn parse_line(line: &[&str]) -> Result<Options, String> {
            parse(&line.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        }

        #[test]
        fn suite_with_all_options() {
            let line = [
                "--auto",
                "--suite",
                "visible-gated",
                "--minor",
                "37",
                "--report",
                "a b.json",
                "--seconds",
                "150",
                "--check-signature",
                "--echo",
                "--scene",
                "--echo",
                "say \"hi\"",
            ];
            assert_eq!(
                parse_line(&line),
                Ok(Options {
                    mode: Mode::Suite(Suite::VisibleGated),
                    minor: 37,
                    report: Some("a b.json".into()),
                    seconds: 150,
                    check_signature: true,
                })
            );
        }

        #[test]
        fn other_modes() {
            assert_eq!(parse_line(&["--scene"]).unwrap().mode, Mode::Scene);
            assert_eq!(parse_line(&["--probe-gpu"]).unwrap().mode, Mode::ProbeGpu);
        }

        #[test]
        fn bad_lines_are_refused() {
            for line in [
                &[][..],
                &["--auto"],
                &["--suite", "core"],
                &["--auto", "--suite", "other"],
                &["--auto", "--suite", "core", "--echo"],
                &["--auto", "--suite", "core", "--minor", "x"],
                &["--auto", "--suite", "core", "--scene"],
                &["--auto", "--suite", "follow"],
                &["--scene", "--unknown"],
                &["--scene", "word"],
            ] {
                assert!(parse_line(line).is_err(), "{line:?}");
            }
        }
    }
}

/// The geometry a game needs: poses, the projection and places in the picture.
#[cfg(any(windows, test))]
mod math {
    use oxivr_core::abi::{FovPort, Posef, Quatf, Sizei, Vector3f};

    /// By rows, for column vectors.
    pub type Matrix = [[f32; 4]; 4];

    fn multiply(a: Quatf, b: Quatf) -> Quatf {
        Quatf {
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        }
    }

    fn conjugate(q: Quatf) -> Quatf {
        Quatf {
            x: -q.x,
            y: -q.y,
            z: -q.z,
            w: q.w,
        }
    }

    pub fn rotate(q: Quatf, v: Vector3f) -> Vector3f {
        let pure = Quatf {
            x: v.x,
            y: v.y,
            z: v.z,
            w: 0.0,
        };
        let r = multiply(multiply(q, pure), conjugate(q));
        Vector3f {
            x: r.x,
            y: r.y,
            z: r.z,
        }
    }

    /// The pose `child`, given relative to `parent`, in the space of `parent`.
    pub fn compose(parent: Posef, child: Posef) -> Posef {
        let moved = rotate(parent.orientation, child.position);
        Posef {
            orientation: multiply(parent.orientation, child.orientation),
            position: Vector3f {
                x: parent.position.x + moved.x,
                y: parent.position.y + moved.y,
                z: parent.position.z + moved.z,
            },
        }
    }

    pub fn invert(pose: Posef) -> Posef {
        let orientation = conjugate(pose.orientation);
        let p = rotate(orientation, pose.position);
        Posef {
            orientation,
            position: Vector3f {
                x: -p.x,
                y: -p.y,
                z: -p.z,
            },
        }
    }

    /// Scales first, then applies the pose.
    pub fn matrix(pose: Posef, scale: Vector3f) -> Matrix {
        let axis = |x, y, z| rotate(pose.orientation, Vector3f { x, y, z });
        let (x, y, z) = (
            axis(scale.x, 0.0, 0.0),
            axis(0.0, scale.y, 0.0),
            axis(0.0, 0.0, scale.z),
        );
        let p = pose.position;
        [
            [x.x, y.x, z.x, p.x],
            [x.y, y.y, z.y, p.y],
            [x.z, y.z, z.z, p.z],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// Direct3D projection of a view that looks along -Z.
    pub fn projection(fov: FovPort, near: f32, far: f32) -> Matrix {
        let (width, height, depth) = (fov.left + fov.right, fov.up + fov.down, far - near);
        [
            [2.0 / width, 0.0, (fov.right - fov.left) / width, 0.0],
            [0.0, 2.0 / height, (fov.up - fov.down) / height, 0.0],
            [0.0, 0.0, -far / depth, -near * far / depth],
            [0.0, 0.0, -1.0, 0.0],
        ]
    }

    pub fn product(a: Matrix, b: Matrix) -> Matrix {
        std::array::from_fn(|row| {
            std::array::from_fn(|column| (0..4).map(|i| a[row][i] * b[i][column]).sum())
        })
    }

    /// Left, top, right and bottom pixel of a square of 0.06 x 0.06 tangent units. `centre` is
    /// given in tangents to the right of and above the view direction.
    pub fn square(fov: FovPort, size: Sizei, centre: [f32; 2]) -> [i32; 4] {
        let x = |tan: f32| ((fov.left + tan) / (fov.left + fov.right) * size.w as f32) as i32;
        let y = |tan: f32| ((fov.up - tan) / (fov.up + fov.down) * size.h as f32) as i32;
        let [right, up] = centre;
        [x(right - 0.03), y(up + 0.03), x(right + 0.03), y(up - 0.03)]
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const FOV: FovPort = FovPort {
            up: 1.1,
            down: 1.15,
            left: 1.2,
            right: 0.95,
        };

        fn vector(x: f32, y: f32, z: f32) -> Vector3f {
            Vector3f { x, y, z }
        }

        fn near(a: Vector3f, b: Vector3f) -> bool {
            (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5
        }

        fn left_turn(position: Vector3f) -> Posef {
            let half = std::f32::consts::FRAC_1_SQRT_2;
            Posef {
                orientation: Quatf {
                    x: 0.0,
                    y: half,
                    z: 0.0,
                    w: half,
                },
                position,
            }
        }

        #[test]
        fn poses() {
            let head = left_turn(vector(1.0, 2.0, 3.0));
            // Turned 90 degrees to the left, "ahead" is -X and "right" is -Z.
            assert!(near(
                rotate(head.orientation, vector(0.0, 0.0, -1.0)),
                vector(-1.0, 0.0, 0.0)
            ));
            let eye = Posef {
                position: vector(0.5, 0.0, 0.0),
                ..Posef::IDENTITY
            };
            assert!(near(compose(head, eye).position, vector(1.0, 2.0, 2.5)));
            assert!(near(
                compose(invert(head), head).position,
                vector(0.0, 0.0, 0.0)
            ));
            let m = matrix(head, vector(2.0, 1.0, 1.0));
            assert!(near(
                vector(m[0][0] + m[0][3], m[1][0] + m[1][3], m[2][0] + m[2][3]),
                vector(1.0, 2.0, 1.0)
            ));
        }

        #[test]
        fn projection_reaches_the_edges() {
            let p = projection(FOV, 0.1, 10.0);
            let project = |x: f32, y: f32, z: f32| {
                let row = |r: usize| p[r][0] * x + p[r][1] * y + p[r][2] * z + p[r][3];
                vector(row(0) / row(3), row(1) / row(3), row(2) / row(3))
            };
            // Upper right corner on the near plane, lower left corner on the far plane.
            assert!(near(project(0.095, 0.11, -0.1), vector(1.0, 1.0, 0.0)));
            assert!(near(project(-12.0, -11.5, -10.0), vector(-1.0, -1.0, 1.0)));
            assert_eq!(
                product(matrix(Posef::IDENTITY, vector(1.0, 1.0, 1.0)), p),
                p
            );
        }

        #[test]
        fn square_is_right_of_and_above_the_view_direction() {
            let [left, top, right, bottom] = square(FOV, Sizei { w: 512, h: 512 }, [0.3, 0.2]);
            // (1.2 + 0.3) / 2.15 * 512 and (1.1 - 0.2) / 2.25 * 512
            assert!(((left + right) as f32 / 2.0 - 357.2).abs() < 1.5);
            assert!(((top + bottom) as f32 / 2.0 - 204.8).abs() < 1.5);
            assert!(right - left >= 13 && bottom - top >= 13);
        }
    }
}
