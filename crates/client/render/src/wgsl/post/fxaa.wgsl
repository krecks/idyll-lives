// FXAA 3.11, quality preset 12 (pass 13): Low's anti-aliasing, on the composed 8-bit picture (`compose`), onto the
// canvas, with the night grade at its end (the order: image processing, FXAA, grade). The `MALI` variant is dropped.
//@ pipeline fxaa passes=post vertex=none target=canvas

#include "post/block.wgsl"

fn gameFxaaTex(c: vec2f) -> vec4f { return textureSampleLevel(source, smp, c, 0.0); }
fn gameFxaaOut(c: vec4f, px: vec2f) -> vec4f {
    let ign = fract(52.9829189 * fract(dot(px, vec2f(0.06711056, 0.00583715))));
    let dither = (ign - 0.5) / 255.0;
    let g = night_grade(clamp(c.rgb, vec3f(0.0), vec3f(1.0)), post.tone.z) + vec3f(dither);
    return vec4f(clamp(g, vec3f(0.0), vec3f(1.0)), 1.0);
}
/// FXAA's quality settings: full sub-pixel removal, the documented edge thresholds.
const FXAA_SUBPIX: f32 = 1.0;
const FXAA_EDGE_THRESHOLD: f32 = 0.166;
const FXAA_EDGE_THRESHOLD_MIN: f32 = 0.0833;

/// Rec. 709 luma of a gamma-space colour.
fn FxaaLuma(c: vec4f) -> f32 { return dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722)); }

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let rcp = 1.0 / vec2f(textureDimensions(source));
    var pos = in.uv;
    let centre = gameFxaaTex(pos);
    let lumaM = FxaaLuma(centre);
    var lumaN = FxaaLuma(gameFxaaTex(pos + vec2f(0.0, -rcp.y)));
    var lumaS = FxaaLuma(gameFxaaTex(pos + vec2f(0.0, rcp.y)));
    let lumaW = FxaaLuma(gameFxaaTex(pos + vec2f(-rcp.x, 0.0)));
    let lumaE = FxaaLuma(gameFxaaTex(pos + vec2f(rcp.x, 0.0)));
    let most = max(max(max(lumaN, lumaS), max(lumaW, lumaE)), lumaM);
    let least = min(min(min(lumaN, lumaS), min(lumaW, lumaE)), lumaM);
    let range = most - least;
    // Too little local contrast: no edge here.
    if (range < max(FXAA_EDGE_THRESHOLD_MIN, most * FXAA_EDGE_THRESHOLD)) {
        return gameFxaaOut(centre, in.clip.xy);
    }
    let lumaNW = FxaaLuma(gameFxaaTex(pos + vec2f(-rcp.x, -rcp.y)));
    let lumaNE = FxaaLuma(gameFxaaTex(pos + vec2f(rcp.x, -rcp.y)));
    let lumaSW = FxaaLuma(gameFxaaTex(pos + vec2f(-rcp.x, rcp.y)));
    let lumaSE = FxaaLuma(gameFxaaTex(pos + vec2f(rcp.x, rcp.y)));

    // Horizontal or vertical edge: the larger second difference across rows or columns (weights 1 2 1).
    let edgeHorz = abs(lumaNW + lumaSW - 2.0 * lumaW) + 2.0 * abs(lumaN + lumaS - 2.0 * lumaM)
        + abs(lumaNE + lumaSE - 2.0 * lumaE);
    let edgeVert = abs(lumaNW + lumaNE - 2.0 * lumaN) + 2.0 * abs(lumaW + lumaE - 2.0 * lumaM)
        + abs(lumaSW + lumaSE - 2.0 * lumaS);
    let horzSpan = edgeHorz >= edgeVert;

    // The sub-pixel blend: the 3x3 neighbourhood's low-pass against the centre.
    let average = (2.0 * (lumaN + lumaS + lumaW + lumaE) + lumaNW + lumaNE + lumaSW + lumaSE) / 12.0;
    let subpixC = clamp(abs(average - lumaM) / range, 0.0, 1.0);
    let subpix = (-2.0 * subpixC + 3.0) * subpixC * subpixC;

    // The side of the edge with the steeper gradient.
    if (!horzSpan) {
        lumaN = lumaW;
        lumaS = lumaE;
    }
    var lengthSign = select(rcp.x, rcp.y, horzSpan);
    let gradientN = lumaN - lumaM;
    let gradientS = lumaS - lumaM;
    let pairN = abs(gradientN) >= abs(gradientS);
    let gradientScaled = max(abs(gradientN), abs(gradientS)) * 0.25;
    if (pairN) {
        lengthSign = -lengthSign;
    }
    let lumaLocal = select(lumaS + lumaM, lumaN + lumaM, pairN) * 0.5;
    let lumaMLTZero = lumaM - lumaLocal < 0.0;

    // Walk both ways along the edge, half a texel over onto it, until the luma leaves the edge's pair.
    let along = select(vec2f(0.0, rcp.y), vec2f(rcp.x, 0.0), horzSpan);
    var start = pos;
    if (horzSpan) {
        start.y += lengthSign * 0.5;
    } else {
        start.x += lengthSign * 0.5;
    }
    var steps = array<f32, 5>(1.0, 1.5, 2.0, 4.0, 12.0);
    var posN = start - along * steps[0];
    var posP = start + along * steps[0];
    var endN = FxaaLuma(gameFxaaTex(posN)) - lumaLocal;
    var endP = FxaaLuma(gameFxaaTex(posP)) - lumaLocal;
    var doneN = abs(endN) >= gradientScaled;
    var doneP = abs(endP) >= gradientScaled;
    // (Each end not yet done steps on, then is read again; after the last step there is no read.)
    for (var i = 1; i < 5; i++) {
        if (doneN && doneP) {
            break;
        }
        if (!doneN) {
            posN -= along * steps[i];
        }
        if (!doneP) {
            posP += along * steps[i];
        }
        if (i == 4) {
            break;
        }
        if (!doneN) {
            endN = FxaaLuma(gameFxaaTex(posN)) - lumaLocal;
            doneN = abs(endN) >= gradientScaled;
        }
        if (!doneP) {
            endP = FxaaLuma(gameFxaaTex(posP)) - lumaLocal;
            doneP = abs(endP) >= gradientScaled;
        }
    }
    var dstN = pos.x - posN.x;
    var dstP = posP.x - pos.x;
    if (!horzSpan) {
        dstN = pos.y - posN.y;
        dstP = posP.y - pos.y;
    }
    let goodSpan = select((endP < 0.0) != lumaMLTZero, (endN < 0.0) != lumaMLTZero, dstN < dstP);
    let pixelOffset = 0.5 - min(dstN, dstP) / (dstN + dstP);
    let offset = max(select(0.0, pixelOffset, goodSpan), subpix * subpix * FXAA_SUBPIX);
    if (horzSpan) {
        pos.y += offset * lengthSign;
    } else {
        pos.x += offset * lengthSign;
    }
    return gameFxaaOut(gameFxaaTex(pos), in.clip.xy);
}
