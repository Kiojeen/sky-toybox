// Where clouds may begin: the first of two passes, see `cloud_field.wgsl`. Each fragment stands
// for a tile of pixels and marches the cone that holds all their rays, so the second pass skips
// the empty air before a cloud, and whole tiles that see none or see it behind something solid.

const CLOUD_TILE: i32 = 8;

@group(2) @binding(0) var solid_depth: texture_depth_2d;

// Distance to what is solid, along the ray through a pixel; far away for the sky.
fn solid_distance(px: vec2i) -> f32 {
    let depth = textureLoad(solid_depth, px, 0);
    if depth <= 0.0 {
        return 1.0e7;
    }
    let uv = (vec2f(px) + 0.5) * frame.viewport.zw;
    let w = frame.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    return length(w.xyz / w.w);
}

// x: where to start, or minus that less one when that is in a cloud or at its edge; y: where to end. Nothing
// to see when x >= y; y is below zero when that is because something solid is in front.
@fragment
fn fs_reach(i: FsOut) -> @location(0) vec4f {
    let corner = vec2i(i.clip.xy) * CLOUD_TILE;
    let size = vec2i(textureDimensions(solid_depth));
    let uv = (vec2f(corner) + 0.5 * f32(CLOUD_TILE)) * frame.viewport.zw;
    let rd = view_dir(uv);
    let edge = view_dir((vec2f(corner) - 0.5) * frame.viewport.zw);
    // How wide the cone is at a distance of one.
    let spread = length(edge - rd);

    // The tile's rays enter and leave the box a little before and after its middle one, which
    // only matters at the box's edges; there is no cloud there.
    let span = cloud_span(rd);
    if span.x >= span.y {
        return vec4f(1.0, 0.0, 0.0, 0.0);
    }
    var far = 0.0;
    for (var y = 0; y < CLOUD_TILE; y++) {
        for (var x = 0; x < CLOUD_TILE; x++) {
            far = max(far, solid_distance(min(corner + vec2i(x, y), size - 1)));
        }
    }
    let end = min(span.y, far);
    var t = span.x;
    if cloud_distance(frame.eye.xyz + rd * t) <= 0.3 {
        return vec4f(-1.0 - t, end, 0.0, 0.0);
    }
    for (var s = 0; s < 96; s++) {
        // Stops short of where any of the tile's rays may already count as a hit.
        let room = cloud_distance(frame.eye.xyz + rd * t) - (1.5 * spread + CLOUD_CONE) * t;
        if room <= 0.05 || t > end {
            break;
        }
        t += room;
    }
    if t > end {
        return vec4f(1.0, select(0.0, -1.0, far < span.y), 0.0, 0.0);
    }
    return vec4f(t, span.y, 0.0, 0.0);
}
