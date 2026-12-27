//! The FOV stencil, in the suites `core` and `picture`. A runtime without a visibility mask gives
//! the shapes of a headset that hides nothing, and the same rules hold for them.

use std::ptr::null_mut;

use oxivr_core::abi::*;
use serde_json::json;

use crate::checks::Outcome;
use crate::libovr::{Api, Game};
use crate::report::Report;

#[derive(Debug, PartialEq)]
struct Mesh {
    vertices: Vec<Vector2f>,
    indices: Vec<u16>,
}

/// Asks for the sizes first, then for the mesh, like a game.
fn read(ask: impl Fn(&mut StencilMeshBuffer) -> OvrResult) -> Result<Mesh, String> {
    let mut buffer = StencilMeshBuffer::default();
    let result = ask(&mut buffer);
    if result != SUCCESS {
        return Err(format!("the sizes of a stencil mesh: {result}"));
    }
    let (vertices, indices) = (buffer.used_vertices, buffer.used_indices);
    let mut mesh = Mesh {
        vertices: vec![Vector2f::default(); usize::try_from(vertices).unwrap_or(0)],
        indices: vec![0; usize::try_from(indices).unwrap_or(0)],
    };
    buffer = StencilMeshBuffer {
        alloc_vertices: vertices,
        vertices: mesh.vertices.as_mut_ptr(),
        alloc_indices: indices,
        indices: mesh.indices.as_mut_ptr(),
        ..Default::default()
    };
    let result = ask(&mut buffer);
    if result != SUCCESS || (buffer.used_vertices, buffer.used_indices) != (vertices, indices) {
        return Err(format!("a stencil mesh: {result}, {buffer:?}"));
    }
    Ok(mesh)
}

/// Twice the area of a triangle, above 0 when it is clockwise on the screen, where y goes down.
fn cross(a: Vector2f, b: Vector2f, c: Vector2f) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn area(vertices: &[Vector2f]) -> f32 {
    let triangles = vertices.as_chunks::<3>().0.iter();
    triangles.map(|&[a, b, c]| cross(a, b, c) / 2.0).sum()
}

fn near(a: Vector2f, b: Vector2f) -> bool {
    (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4
}

pub fn check(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let mut samples = Vec::new();
    for eye in 0..2 {
        samples.push(one_eye(&game, eye, r)?);
    }
    r.sample("stencil", json!(samples));
    errors(&game, r);
    Ok(())
}

fn describe(game: &Game, eye: usize, stencil_type: i32) -> FovStencilDesc {
    FovStencilDesc {
        stencil_type,
        flags: 0,
        eye: eye as i32,
        fov: game.hmd.default_eye_fov[eye],
        rotation: game.render_desc(eye).hmd_to_eye_pose.orientation,
    }
}

fn one_eye(game: &Game, eye: usize, r: &mut Report) -> Result<serde_json::Value, String> {
    let api = game.api;
    let ask = |desc: &FovStencilDesc| {
        read(|buffer| unsafe { (api.get_fov_stencil)(game.session(), desc, buffer) })
    };
    let get = |stencil_type| ask(&describe(game, eye, stencil_type));
    let hidden = get(STENCIL_HIDDEN_AREA)?;
    let visible = get(STENCIL_VISIBLE_AREA)?;
    let line = get(STENCIL_BORDER_LINE)?;
    let rectangle = get(STENCIL_VISIBLE_RECTANGLE)?;

    for (name, mesh) in [("hidden", &hidden), ("visible", &visible)] {
        let count = mesh.vertices.len();
        let ok = count >= 3
            && count % 3 == 0
            && mesh.indices.iter().map(|&i| usize::from(i)).eq(0..count);
        r.check(
            &format!("eye {eye}: {name} area has its own vertices for each triangle"),
            ok,
            "indices 0, 1, 2, ...",
            (count, &mesh.indices),
        );
        let triangles = mesh.vertices.as_chunks::<3>().0.iter();
        let turned = triangles
            .filter(|&&[a, b, c]| cross(a, b, c) < -1e-6)
            .count();
        r.equal(
            &format!("eye {eye}: {name} triangles that are not clockwise"),
            0,
            turned,
        );
    }
    for (name, mesh) in [
        ("hidden area", &hidden),
        ("visible area", &visible),
        ("border line", &line),
        ("rectangle", &rectangle),
    ] {
        let inside = |v: &Vector2f| (0.0..=1.0).contains(&v.x) && (0.0..=1.0).contains(&v.y);
        let outside: Vec<_> = mesh.vertices.iter().filter(|v| !inside(v)).collect();
        r.check(
            &format!("eye {eye}: {name} lies in the view"),
            outside.is_empty(),
            "0..=1",
            outside,
        );
    }

    let (hidden_area, visible_area) = (area(&hidden.vertices), area(&visible.vertices));
    let sum = hidden_area + visible_area;
    r.check(
        &format!("eye {eye}: hidden and visible area together"),
        (sum - 1.0).abs() <= 0.01,
        "1 within 0.01",
        (hidden_area, visible_area),
    );
    border(eye, &line, visible_area, r);
    visible_rectangle(eye, &rectangle, &visible, r);

    for (stencil_type, own) in [&hidden, &visible, &line, &rectangle]
        .into_iter()
        .enumerate()
    {
        let desc = describe(game, eye, stencil_type as i32);
        let flipped = ask(&FovStencilDesc {
            flags: STENCIL_FLAG_BOTTOM_LEFT,
            ..desc
        })?;
        let ok = flipped.indices == own.indices
            && flipped.vertices.len() == own.vertices.len()
            && own
                .vertices
                .iter()
                .zip(&flipped.vertices)
                .all(|(v, flipped)| near(Vector2f { y: 1.0 - v.y, ..*v }, *flipped));
        r.check(
            &format!("eye {eye}: type {stencil_type} with y upwards"),
            ok,
            "the same mesh with 1 - y",
            &flipped,
        );

        let old = ViewportStencilDesc {
            stencil_type: desc.stencil_type,
            eye: desc.eye,
            fov: desc.fov,
            rotation: desc.rotation,
        };
        let old =
            read(|buffer| unsafe { (api.get_viewport_stencil)(game.session(), &old, buffer) })?;
        r.check(
            &format!("eye {eye}: type {stencil_type} from ovr_GetViewportStencil"),
            old == *own,
            "the same mesh",
            old,
        );
    }

    // Three equal points: the runtime has no mask, and the shapes do not depend on the view.
    let no_mask = hidden.vertices == [Vector2f::default(); 3];
    if no_mask {
        full_view(eye, [&visible, &line, &rectangle], r);
    } else {
        other_view(eye, ask, &describe(game, eye, 0), [&hidden, &visible], r)?;
    }

    let triangles = hidden.vertices.as_chunks::<3>().0.iter();
    let moment: f32 = triangles
        .map(|&[a, b, c]| cross(a, b, c) / 2.0 * (a.x + b.x + c.x) / 3.0)
        .sum();
    let centre = (hidden_area > 0.0).then(|| moment / hidden_area);
    Ok(json!({ "hidden_area": hidden_area, "hidden_x": centre }))
}

/// Each edge begins where the one before it ends, and the line surrounds the visible area.
fn border(eye: usize, line: &Mesh, visible_area: f32, r: &mut Report) {
    let edges = line.indices.as_chunks::<2>().0;
    let next = edges.iter().cycle().skip(1);
    let closed = edges.len() == line.vertices.len()
        && line.indices.len() == 2 * edges.len()
        && edges
            .iter()
            .zip(next)
            .all(|(edge, next)| edge[1] == next[0]);
    r.check(
        &format!("eye {eye}: border line is closed"),
        closed,
        "2 indices for each vertex, end to end",
        &line.indices,
    );
    let vertex = |index: u16| line.vertices.get(usize::from(index)).copied();
    let sum: f32 = edges
        .iter()
        .filter_map(|&[a, b]| Some((vertex(a)?, vertex(b)?)))
        .map(|(a, b)| a.x * b.y - a.y * b.x)
        .sum();
    let inside = sum.abs() / 2.0;
    r.check(
        &format!("eye {eye}: area inside the border line"),
        (inside - visible_area).abs() <= 0.01,
        &format!("{visible_area} within 0.01"),
        inside,
    );
}

fn visible_rectangle(eye: usize, rectangle: &Mesh, visible: &Mesh, r: &mut Report) {
    let name = format!("eye {eye}: visible rectangle");
    let [a, b, c, d] = rectangle.vertices[..] else {
        r.check(&name, false, "4 vertices", rectangle);
        return;
    };
    let upright = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x && a.x < b.x && a.y < d.y;
    let ok = upright && rectangle.indices == [0, 1, 2, 0, 2, 3];
    r.check(&name, ok, "clockwise from the top left", rectangle);

    let seen = |p: Vector2f| {
        let mut triangles = visible.vertices.as_chunks::<3>().0.iter();
        triangles.any(|&[a, b, c]| {
            [cross(a, b, p), cross(b, c, p), cross(c, a, p)]
                .iter()
                .all(|&side| side >= -1e-5)
        })
    };
    // From 1 % to 99 % of the rectangle, so rounding at its edge does not count.
    let place = |i: i32| 0.01 + 0.98 * i as f32 / 10.0;
    let hidden: Vec<_> = (0..=10)
        .flat_map(|x| (0..=10).map(move |y| (x, y)))
        .map(|(x, y)| Vector2f {
            x: a.x + place(x) * (c.x - a.x),
            y: a.y + place(y) * (c.y - a.y),
        })
        .filter(|&p| !seen(p))
        .collect();
    r.check(
        &format!("{name} lies in the visible area"),
        hidden.is_empty(),
        "no hidden point",
        hidden,
    );
}

/// The shapes of a headset that hides nothing.
fn full_view(eye: usize, [visible, line, rectangle]: [&Mesh; 3], r: &mut Report) {
    let [a, b, c, d] =
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Vector2f { x, y });
    r.equal(
        &format!("eye {eye}: rectangle without a mask"),
        &vec![a, b, c, d],
        &rectangle.vertices,
    );
    // The original's order within these two is not known, so only their size is compared. The
    // checks of the areas say the rest.
    r.equal(
        &format!("eye {eye}: vertices of the visible area and the line without a mask"),
        (6, 5),
        (visible.vertices.len(), line.vertices.len()),
    );
}

/// In a view 1.5 times as wide and high, the visible area keeps its tangents, and the hidden
/// area still reaches the edge.
fn other_view(
    eye: usize,
    ask: impl Fn(&FovStencilDesc) -> Result<Mesh, String>,
    desc: &FovStencilDesc,
    [hidden, visible]: [&Mesh; 2],
    r: &mut Report,
) -> Outcome {
    let own = desc.fov;
    let fov = FovPort {
        up: own.up * 1.5,
        down: own.down * 1.5,
        left: own.left * 1.5,
        right: own.right * 1.5,
    };
    let wide = |stencil_type| {
        ask(&FovStencilDesc {
            stencil_type,
            fov,
            ..*desc
        })
    };
    // Every side grows by the same factor, so the view direction stays at the same place.
    let ahead = Vector2f {
        x: own.left / (own.left + own.right),
        y: own.up / (own.up + own.down),
    };
    let moved = |v: &Vector2f| Vector2f {
        x: ahead.x + (v.x - ahead.x) / 1.5,
        y: ahead.y + (v.y - ahead.y) / 1.5,
    };
    let seen = wide(STENCIL_VISIBLE_AREA)?;
    let ok = seen.vertices.len() == visible.vertices.len()
        && visible
            .vertices
            .iter()
            .zip(&seen.vertices)
            .all(|(v, seen)| near(moved(v), *seen));
    r.check(
        &format!("eye {eye}: visible area in a wider view"),
        ok,
        "the same tangents",
        &seen,
    );

    let rim = wide(STENCIL_HIDDEN_AREA)?;
    let stays = |own: f32, wide: f32| (own != 0.0 && own != 1.0) || own == wide;
    let ok = rim.vertices.len() == hidden.vertices.len()
        && hidden
            .vertices
            .iter()
            .zip(&rim.vertices)
            .all(|(v, wide)| stays(v.x, wide.x) && stays(v.y, wide.y));
    r.check(
        &format!("eye {eye}: hidden area in a wider view"),
        ok,
        "points on the edge stay on the edge",
        &rim,
    );
    Ok(())
}

fn errors(game: &Game, r: &mut Report) {
    const UNTOUCHED: Vector2f = Vector2f { x: -7.0, y: -7.0 };
    let good = describe(game, 0, STENCIL_VISIBLE_AREA);
    let call = |session, desc: &FovStencilDesc, buffer: &mut StencilMeshBuffer| unsafe {
        (game.api.get_fov_stencil)(session, desc, buffer)
    };
    let mut sizes = StencilMeshBuffer::default();
    r.equal(
        "sizes only",
        SUCCESS,
        call(game.session(), &good, &mut sizes),
    );
    let used = (sizes.used_vertices, sizes.used_indices);
    r.check("sizes", used.0 > 0 && used.1 > 0, "above 0", used);

    let mut vertices = vec![UNTOUCHED; used.0.max(1) as usize];
    let mut indices = vec![u16::MAX; used.1.max(1) as usize];
    // Vertex and index counts, whether both pointers are given, the result, and the number of
    // written vertices.
    for (name, room, pointers, expected, written) in [
        ("NULL buffers", used, false, SUCCESS, 0),
        ("room for 0", (0, 0), true, SUCCESS, 0),
        (
            "vertex buffer too small",
            (used.0 - 1, used.1),
            true,
            ERROR_INVALID_PARAMETER,
            0,
        ),
        (
            "index buffer too small",
            (used.0, used.1 - 1),
            true,
            ERROR_INVALID_PARAMETER,
            used.0 as usize,
        ),
    ] {
        vertices.fill(UNTOUCHED);
        indices.fill(u16::MAX);
        let mut buffer = StencilMeshBuffer {
            alloc_vertices: room.0,
            alloc_indices: room.1,
            ..Default::default()
        };
        if pointers {
            buffer.vertices = vertices.as_mut_ptr();
            buffer.indices = indices.as_mut_ptr();
        }
        let result = call(game.session(), &good, &mut buffer);
        let actual = (
            result,
            (buffer.used_vertices, buffer.used_indices),
            vertices.iter().filter(|&&v| v != UNTOUCHED).count(),
            indices.iter().any(|&i| i != u16::MAX),
        );
        r.equal(name, (expected, used, written, false), actual);
    }

    for (name, session, expected, eye, stencil_type) in [
        ("NULL session", null_mut(), ERROR_INVALID_SESSION, 2, 4),
        ("eye 2", game.session(), ERROR_INVALID_PARAMETER, 2, 0),
        ("eye -1", game.session(), ERROR_INVALID_PARAMETER, -1, 0),
        ("type 4", game.session(), ERROR_INVALID_PARAMETER, 0, 4),
    ] {
        let desc = FovStencilDesc {
            eye,
            stencil_type,
            ..good
        };
        let mut buffer = StencilMeshBuffer::default();
        r.equal(name, expected, call(session, &desc, &mut buffer));
    }
}
