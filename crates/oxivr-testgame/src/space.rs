//! The tracking origin and the play area: two groups of the suite `core`.

use std::ptr::{null, null_mut};

use oxivr_core::abi::*;
use serde_json::{Value, json};

use crate::checks::{Check, Outcome, start_picture};
use crate::libovr::{Api, Game};
use crate::math::{at, compose, invert, level, pitch, rotate, yaw};
use crate::report::Report;

pub const GROUPS: [(&str, Check); 2] = [("origin", origin), ("boundary", boundary)];

/// The types of `ovrTrackingOrigin`, which are also places in an array.
const ORIGINS: [(i32, &str); 2] = [
    (TRACKING_ORIGIN_EYE_LEVEL, "eye level"),
    (TRACKING_ORIGIN_FLOOR_LEVEL, "floor level"),
];

fn is_near(a: Posef, b: Posef, metres: f32, degrees: f32) -> bool {
    let apart = compose(invert(a), b);
    let (p, q) = (apart.position, apart.orientation);
    p.x.hypot(p.y).hypot(p.z) <= metres
        && q.x.hypot(q.y).hypot(q.z) <= (degrees.to_radians() / 2.0).sin()
}

fn specify(game: &Game, origin: Posef) -> OvrResult {
    unsafe { (game.api.specify_origin)(game.session(), origin) }
}

fn set_origin(game: &Game, origin: i32) -> Outcome {
    let result = game.set_origin(origin);
    game.api.ok("ovr_SetTrackingOriginType", result)
}

/// The head and the calibrated origin in one type of origin.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    head: Posef,
    calibrated: Posef,
}

/// What the game sees in each type of origin. The current type stays.
fn look(game: &Game) -> Result<[Seen; 2], String> {
    let current = unsafe { (game.api.get_tracking_origin_type)(game.session()) };
    let mut seen = [Seen::default(); 2];
    for (origin, _) in ORIGINS {
        set_origin(game, origin)?;
        let state = game.tracking(0.0);
        seen[origin as usize] = Seen {
            head: state.head.pose,
            calibrated: state.calibrated_origin,
        };
    }
    set_origin(game, current)?;
    Ok(seen)
}

/// Checks that `call` moves both origins to the pose that `target` makes from the head. Both poses
/// are in the origin of type `current`.
fn moves(
    game: &Game,
    r: &mut Report,
    current: i32,
    name: &str,
    call: impl FnOnce() -> OvrResult,
    target: impl FnOnce(Posef) -> Posef,
) -> Outcome {
    let before = look(game)?;
    r.equal(name, SUCCESS, call());
    let after = look(game)?;
    let old_head = before[current as usize].head;
    let target = target(old_head);
    for (origin, kind) in ORIGINS {
        let (before, after) = (before[origin as usize], after[origin as usize]);
        // The head is at the same place in both types, so it tells how one lies in the other.
        let current_in_this = compose(before.head, invert(old_head));
        let mut new_origin = compose(current_in_this, target);
        if origin == TRACKING_ORIGIN_FLOOR_LEVEL {
            // The floor keeps its height.
            new_origin.position.y = 0.0;
        }
        let expected = compose(invert(new_origin), before.head);
        r.check(
            &format!("{name}: head, {kind}"),
            is_near(expected, after.head, 0.02, 1.0),
            &format!("{expected:?}"),
            after.head,
        );
        let in_service = |seen: Seen| compose(invert(seen.calibrated), seen.head);
        let expected = in_service(before);
        r.check(
            &format!("{name}: head in the service's origin, {kind}"),
            is_near(expected, in_service(after), 0.02, 1.0),
            &format!("{expected:?}"),
            in_service(after),
        );
    }
    Ok(())
}

fn origin(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let nobody = null_mut();
    let up = pitch(90.0);
    unsafe {
        let result = (api.recenter)(nobody);
        r.equal("recenter: NULL session", ERROR_INVALID_SESSION, result);
        let result = (api.specify_origin)(nobody, up);
        r.equal("specify: NULL session", ERROR_INVALID_SESSION, result);
    }

    // A move before the first texture must outlive the change to the game's own device.
    let away = compose(at(0.4, 0.3, -0.6), yaw(50.0));
    let eye_level = TRACKING_ORIGIN_EYE_LEVEL;
    let early = "specify before the first texture";
    moves(
        &game,
        r,
        eye_level,
        early,
        || specify(&game, away),
        |_| away,
    )?;
    let before = look(&game)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    let after = look(&game)?;
    for (origin, kind) in ORIGINS {
        let (before, after) = (before[origin as usize], after[origin as usize]);
        // A player moves a little until the picture is there, but not as far as the origin did.
        let ok = is_near(before.head, after.head, 0.1, 10.0);
        let name = format!("the first texture leaves the head, {kind}");
        r.check(&name, ok, &format!("{:?}", before.head), after.head);
        let ok = is_near(before.calibrated, after.calibrated, 0.001, 0.1);
        let name = format!("the first texture leaves the calibrated origin, {kind}");
        let expected = format!("{:?}", before.calibrated);
        r.check(&name, ok, &expected, after.calibrated);
    }

    let roll = Posef {
        // 20 degrees
        orientation: Quatf {
            z: 0.173_648,
            w: 0.984_808,
            ..Default::default()
        },
        ..Posef::IDENTITY
    };
    let ahead = compose(at(-0.3, 0.2, 0.5), yaw(-70.0));
    let tilted = compose(compose(ahead, pitch(-30.0)), roll);
    for (origin, kind) in ORIGINS {
        set_origin(&game, origin)?;
        let name = format!("specify a level pose in {kind}");
        moves(&game, r, origin, &name, || specify(&game, away), |_| away)?;
        let name = format!("specify a tilted pose in {kind}");
        let level_pose = level(tilted);
        moves(
            &game,
            r,
            origin,
            &name,
            || specify(&game, tilted),
            |_| level_pose,
        )?;

        let calibrated = || Ok::<_, String>(look(&game)?.map(|seen| seen.calibrated));
        let before = calibrated()?;
        for (name, pose) in [("up", up), ("down", pitch(-90.0))] {
            let name = format!("specify straight {name} in {kind}");
            r.equal(&name, ERROR_INVALID_PARAMETER, specify(&game, pose));
        }
        let name = format!("a refused pose changes nothing in {kind}");
        r.equal(&name, before, calibrated()?);

        // A level head is then at x = z = 0 without yaw, for eye level also at y = 0. A tilted
        // one is where it is after a turn about the neck from there.
        let recenter = || unsafe { (api.recenter)(game.session()) };
        let name = format!("recenter in {kind}");
        moves(&game, r, origin, &name, recenter, level)?;
    }
    Ok(())
}

// Values that no answer has. They show whether the library wrote.
const NINES: Vector3f = Vector3f {
    x: 9.0,
    y: 9.0,
    z: 9.0,
};
const UNTOUCHED: BoundaryTestResult = BoundaryTestResult {
    triggering: 9,
    distance: 9.0,
    point: NINES,
    normal: NINES,
};

/// `ovr_GetBoundaryGeometry`: the result, the count and the first four points.
fn geometry(game: &Game, boundary: i32) -> (OvrResult, i32, [Vector3f; 4]) {
    // Room for every point of a boundary that has more than four; the library gives about 256 at
    // most.
    let mut points = [NINES; 1024];
    let mut count = -1;
    let result = unsafe {
        let points = points.as_mut_ptr();
        (game.api.get_boundary_geometry)(game.session(), boundary, points, &mut count)
    };
    (result, count, [0, 1, 2, 3].map(|i| points[i]))
}

fn dimensions(game: &Game, boundary: i32) -> (OvrResult, Vector3f) {
    let mut value = NINES;
    let result =
        unsafe { (game.api.get_boundary_dimensions)(game.session(), boundary, &mut value) };
    (result, value)
}

fn test_point(game: &Game, boundary: i32, point: Vector3f) -> (OvrResult, BoundaryTestResult) {
    let mut value = UNTOUCHED;
    let result =
        unsafe { (game.api.test_boundary_point)(game.session(), &point, boundary, &mut value) };
    (result, value)
}

fn test_devices(game: &Game, boundary: i32, devices: i32) -> (OvrResult, BoundaryTestResult) {
    let mut value = UNTOUCHED;
    let result = unsafe { (game.api.test_boundary)(game.session(), devices, boundary, &mut value) };
    (result, value)
}

fn visible(game: &Game) -> (OvrResult, Bool) {
    let mut value = 9;
    let result = unsafe { (game.api.get_boundary_visible)(game.session(), &mut value) };
    (result, value)
}

/// A place given in `origin`, in the space of `origin`.
fn place(origin: Posef, v: Vector3f) -> Vector3f {
    compose(origin, at(v.x, v.y, v.z)).position
}

/// `v` and `by` times the direction `along`.
fn shifted(v: Vector3f, along: Vector3f, by: f32) -> Vector3f {
    Vector3f {
        x: v.x + along.x * by,
        y: v.y + along.y * by,
        z: v.z + along.z * by,
    }
}

fn length(v: Vector3f) -> f32 {
    v.x.hypot(v.y).hypot(v.z)
}

/// Within 2 mm.
fn is_same(a: Vector3f, b: Vector3f) -> bool {
    length(shifted(a, b, -1.0)) < 0.002
}

fn is_same_result(a: BoundaryTestResult, b: BoundaryTestResult) -> bool {
    a.triggering == b.triggering
        && (a.distance - b.distance).abs() < 0.002
        && is_same(a.point, b.point)
        && is_same(a.normal, b.normal)
}

const UP: Vector3f = Vector3f {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};

fn boundary(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    bad_inputs(&game, r);
    let (result, size) = dimensions(&game, BOUNDARY_PLAY_AREA);
    if result == SUCCESS_BOUNDARY_INVALID {
        r.sample("boundary", Value::Null);
        without_boundary(&game, r);
        return Ok(());
    }
    r.equal("dimensions", SUCCESS, result);
    r.sample("boundary", json!([size.x, size.z]));
    let ok = size.x > 0.0 && size.y == 0.0 && size.z > 0.0;
    r.check("size", ok, "a width, 0 and a depth", size);

    for (origin, kind) in ORIGINS {
        set_origin(&game, origin)?;
        room(&game, r, origin, kind, size)?;
    }
    devices(&game, r);
    look_and_visibility(&game, r)
}

/// The refused calls. They are the same with and without a boundary.
fn bad_inputs(game: &Game, r: &mut Report) {
    let (api, session, nobody) = (game.api, game.session(), null_mut());
    let refused = ERROR_INVALID_PARAMETER;
    let point = Vector3f::default();
    for boundary in [0, 2, BOUNDARY_OUTER | BOUNDARY_PLAY_AREA] {
        let answers = [
            geometry(game, boundary).0,
            dimensions(game, boundary).0,
            test_point(game, boundary, point).0,
            test_devices(game, boundary, TRACKED_DEVICE_HMD).0,
        ];
        r.equal(&format!("type {boundary:#x}"), [refused; 4], answers);
    }
    let outer = BOUNDARY_OUTER;
    let (mut count, mut size, mut result, mut shown) = (0, NINES, UNTOUCHED, 0);
    unsafe {
        let answers = [
            (api.get_boundary_geometry)(session, outer, null_mut(), null_mut()),
            (api.get_boundary_dimensions)(session, outer, null_mut()),
            (api.test_boundary_point)(session, null(), outer, &mut result),
            (api.test_boundary_point)(session, &point, outer, null_mut()),
            (api.test_boundary)(session, TRACKED_DEVICE_HMD, outer, null_mut()),
            (api.get_boundary_visible)(session, null_mut()),
            (api.set_boundary_look)(session, null()),
        ];
        r.equal("NULL pointers", [refused; 7], answers);

        let answers = [
            (api.get_boundary_geometry)(nobody, outer, null_mut(), &mut count),
            (api.get_boundary_dimensions)(nobody, outer, &mut size),
            (api.test_boundary_point)(nobody, &point, outer, &mut result),
            (api.test_boundary)(nobody, TRACKED_DEVICE_HMD, outer, &mut result),
            (api.get_boundary_visible)(nobody, &mut shown),
            (api.request_boundary_visible)(nobody, 1),
            (api.set_boundary_look)(nobody, &[1.0; 4]),
            (api.reset_boundary_look)(nobody),
        ];
        r.equal("NULL session", [ERROR_INVALID_SESSION; 8], answers);
    }
}

fn without_boundary(game: &Game, r: &mut Report) {
    let (api, session) = (game.api, game.session());
    let none = SUCCESS_BOUNDARY_INVALID;
    for boundary in [BOUNDARY_OUTER, BOUNDARY_PLAY_AREA] {
        let name = |call: &str| format!("no boundary, {call}, type {boundary:#x}");
        let points = geometry(game, boundary);
        r.equal(&name("points"), (none, 0, [NINES; 4]), points);
        let size = dimensions(game, boundary);
        r.equal(&name("dimensions"), (none, NINES), size);
        let result = test_point(game, boundary, Vector3f::default());
        r.equal(&name("point"), (none, UNTOUCHED), result);
        let result = test_devices(game, boundary, TRACKED_DEVICE_HMD);
        r.equal(&name("head"), (none, UNTOUCHED), result);
    }
    r.equal("no boundary, visible", (none, 9), visible(game));
    if r.allows("no boundary, request") {
        let result = unsafe { (api.request_boundary_visible)(session, 0) };
        r.equal("no boundary, request", none, result);
    }
    let answers = unsafe {
        [
            (api.set_boundary_look)(session, &[1.0; 4]),
            (api.reset_boundary_look)(session),
        ]
    };
    r.equal("no boundary, look", [none; 2], answers);
}

/// The corners and walls of the play area in the current origin, before and after a move of it.
fn room(game: &Game, r: &mut Report, origin: i32, kind: &str, size: Vector3f) -> Outcome {
    let (result, count, points) = geometry(game, BOUNDARY_PLAY_AREA);
    r.equal(&format!("points, {kind}"), (SUCCESS, 4), (result, count));
    if (result, count) != (SUCCESS, 4) {
        return Err("the play area does not have four corners".into());
    }
    let side = |i: usize| shifted(points[(i + 1) % 4], points[i], -1.0);
    let sides = [0, 1, 2, 3].map(side);
    // Seen from above, X goes to the right and Z down.
    let clockwise = (0..4).all(|i| {
        let (a, b) = (sides[i], sides[(i + 1) % 4]);
        a.x * b.z - a.z * b.x > 0.0
    });
    let name = format!("points are clockwise, {kind}");
    r.check(&name, clockwise, "four turns to the right", points);
    let lengths = [size.x, size.z, size.x, size.z];
    let fits = sides
        .iter()
        .zip(lengths)
        .all(|(&side, expected)| (length(side) - expected).abs() < 0.002);
    let name = format!("the sides have the dimensions, {kind}");
    r.check(&name, fits, &format!("{lengths:?}"), sides);
    if origin == TRACKING_ORIGIN_FLOOR_LEVEL {
        let ok = points.iter().all(|point| point.y.abs() < 0.002);
        r.check("points are on the floor", ok, "y = 0", points);
    }

    // For each wall a place 1 cm outside and one 30 cm inside, both 1 m above the floor.
    let mut tested = Vec::new();
    for i in 0..4 {
        let middle = shifted(shifted(points[i], sides[i], 0.5), UP, 1.0);
        let inwards = sides[(i + 1) % 4];
        let inwards = shifted(Vector3f::default(), inwards, 1.0 / length(inwards));
        for (triggering, distance) in [(1, -0.01), (0, 0.3)] {
            let expected = BoundaryTestResult {
                triggering,
                distance,
                point: middle,
                normal: inwards,
            };
            let point = shifted(middle, inwards, distance);
            let (result, actual) = test_point(game, BOUNDARY_PLAY_AREA, point);
            r.check(
                &format!("{distance} m from wall {i}, {kind}"),
                result == SUCCESS && is_same_result(expected, actual),
                &format!("{expected:?}"),
                (result, actual),
            );
            tested.push((point, actual));
        }
    }
    let outer = geometry(game, BOUNDARY_OUTER);
    let ok = outer.0 == SUCCESS
        && outer.1 == 4
        && dimensions(game, BOUNDARY_OUTER) == (SUCCESS, size)
        && points.iter().zip(outer.2).all(|(&a, b)| is_same(a, b))
        && tested.iter().all(|&(point, expected)| {
            let (result, actual) = test_point(game, BOUNDARY_OUTER, point);
            result == SUCCESS && is_same_result(expected, actual)
        });
    let name = format!("both types are the same area, {kind}");
    r.check(&name, ok, &format!("{points:?}"), outer);

    let mut target = compose(at(0.4, 0.3, -0.6), yaw(50.0));
    game.api
        .ok("ovr_SpecifyTrackingOrigin", specify(game, target))?;
    if origin == TRACKING_ORIGIN_FLOOR_LEVEL {
        // The floor keeps its height.
        target.position.y = 0.0;
    }
    let old = invert(target);
    let expected = points.map(|point| place(old, point));
    let (result, count, moved) = geometry(game, BOUNDARY_PLAY_AREA);
    let ok =
        (result, count) == (SUCCESS, 4) && expected.iter().zip(moved).all(|(&a, b)| is_same(a, b));
    let name = format!("points after a move of the origin, {kind}");
    r.check(&name, ok, &format!("{expected:?}"), moved);
    let after = dimensions(game, BOUNDARY_PLAY_AREA);
    let name = format!("dimensions after a move of the origin, {kind}");
    r.equal(&name, (SUCCESS, size), after);
    let results: Vec<_> = tested
        .iter()
        .map(|&(point, _)| test_point(game, BOUNDARY_PLAY_AREA, place(old, point)))
        .collect();
    let ok = tested
        .iter()
        .zip(&results)
        .all(|(&(_, before), &(result, after))| {
            let expected = BoundaryTestResult {
                point: place(old, before.point),
                normal: rotate(old.orientation, before.normal),
                ..before
            };
            result == SUCCESS && is_same_result(expected, after)
        });
    let name = format!("results after a move of the origin, {kind}");
    r.check(&name, ok, "the same places and distances", results);
    Ok(())
}

fn devices(game: &Game, r: &mut Report) {
    let hands = TRACKED_DEVICE_LTOUCH | TRACKED_DEVICE_RTOUCH;
    let unavailable = SUCCESS_DEVICE_UNAVAILABLE;
    for boundary in [BOUNDARY_OUTER, BOUNDARY_PLAY_AREA] {
        let (result, actual) = test_devices(game, boundary, TRACKED_DEVICE_HMD);
        let head = game.tracking(0.0).head.pose.position;
        let (_, expected) = test_point(game, boundary, head);
        // The head may move between the calls.
        let ok = result == SUCCESS && (actual.distance - expected.distance).abs() < 0.02;
        let name = format!("distance of the head, type {boundary:#x}");
        let expected = format!("about {} m", expected.distance);
        r.check(&name, ok, &expected, (result, actual));
        for asked in [0, TRACKED_DEVICE_OBJECT0] {
            let name = format!("device {asked:#x}, type {boundary:#x}");
            r.equal(&name, unavailable, test_devices(game, boundary, asked).0);
        }
        // Hands that the player does not use do not count.
        if game.input(CONTROLLER_ACTIVE).0 == unavailable {
            let name = format!("idle hands, type {boundary:#x}");
            r.equal(&name, unavailable, test_devices(game, boundary, hands).0);
        }
    }
}

fn look_and_visibility(game: &Game, r: &mut Report) -> Outcome {
    let (api, session) = (game.api, game.session());
    let request = |visible| unsafe { (api.request_boundary_visible)(session, visible) };
    if r.allows("request") {
        r.equal("request", SUCCESS, request(1));
        r.equal("visible after a request", (SUCCESS, 1), visible(game));
        r.equal("end of the request", SUCCESS, request(0));
    }
    let all = TRACKED_DEVICE_HMD | TRACKED_DEVICE_LTOUCH | TRACKED_DEVICE_RTOUCH;
    let (result, nearest) = test_devices(game, BOUNDARY_OUTER, all);
    api.ok("ovr_TestBoundary", result)?;
    r.equal(
        "visible without a request only when a device is near",
        (SUCCESS, nearest.triggering),
        visible(game),
    );
    unsafe {
        let result = (api.set_boundary_look)(session, &[1.0, 0.0, 0.0, 1.0]);
        r.equal("look", SUCCESS, result);
        r.equal("default look", SUCCESS, (api.reset_boundary_look)(session));
    }
    Ok(())
}
