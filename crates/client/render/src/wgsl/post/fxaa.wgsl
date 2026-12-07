// Holds code ported from Babylon.js 9.30: FXAA (`fxaa.fragment.fx`).
// Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and notice are in
// crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt.
//
// FXAA 3.11, quality preset 12 (RUST-PLAN.md 2.1 pass 13, R-10; today's `shaders/post.ts` `FXAA`, the original's
// `fxaa.fragment.fx`, verbatim but for its reads): Low's anti-aliasing, on the composed 8-bit picture (`compose`),
// onto the canvas, with the night grade at its end (the order: image processing, FXAA, grade). The `MALI` variant is
// dropped (RUST-PLAN.md 6, row 12).
//@ pipeline fxaa passes=post vertex=none target=canvas

#include "post/block.wgsl"

const fxaaQualitySubpix: f32 = 1.0;
const fxaaQualityEdgeThreshold: f32 = 0.166;
const fxaaQualityEdgeThresholdMin: f32 = 0.0833;
const kLumaCoefficients: vec3f = vec3f(0.2126, 0.7152, 0.0722);
fn gameFxaaTex(c: vec2f) -> vec4f { return textureSampleLevel(source, smp, c, 0.0); }
fn gameFxaaOut(c: vec4f) -> vec4f { return vec4f(night_grade(clamp(c.rgb, vec3f(0.0), vec3f(1.0)), post.tone.z), 1.0); }
fn FxaaLuma(rgba: vec4f) -> f32 { return dot(rgba.rgb, kLumaCoefficients); }
@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
	let texelSize = 1.0 / vec2f(textureDimensions(source));
	let vUV = in.uv;
	let sampleCoordS = vUV + vec2f(0.0, 1.0) * texelSize;
	let sampleCoordE = vUV + vec2f(1.0, 0.0) * texelSize;
	let sampleCoordN = vUV + vec2f(0.0, -1.0) * texelSize;
	let sampleCoordW = vUV + vec2f(-1.0, 0.0) * texelSize;
	let sampleCoordNW = vUV + vec2f(-1.0, -1.0) * texelSize;
	let sampleCoordSE = vUV + vec2f(1.0, 1.0) * texelSize;
	let sampleCoordNE = vUV + vec2f(1.0, -1.0) * texelSize;
	let sampleCoordSW = vUV + vec2f(-1.0, 1.0) * texelSize;
	var posM: vec2f;
	posM.x = vUV.x;
	posM.y = vUV.y;
	let rgbyM = gameFxaaTex(vUV);
	let lumaM = FxaaLuma(rgbyM);
	var lumaS = FxaaLuma(gameFxaaTex(sampleCoordS));
	let lumaE = FxaaLuma(gameFxaaTex(sampleCoordE));
	var lumaN = FxaaLuma(gameFxaaTex(sampleCoordN));
	let lumaW = FxaaLuma(gameFxaaTex(sampleCoordW));
	let maxSM = max(lumaS, lumaM);
	let minSM = min(lumaS, lumaM);
	let maxESM = max(lumaE, maxSM);
	let minESM = min(lumaE, minSM);
	let maxWN = max(lumaN, lumaW);
	let minWN = min(lumaN, lumaW);
	let rangeMax = max(maxWN, maxESM);
	let rangeMin = min(minWN, minESM);
	let rangeMaxScaled = rangeMax * fxaaQualityEdgeThreshold;
	let range = rangeMax - rangeMin;
	let rangeMaxClamped = max(fxaaQualityEdgeThresholdMin, rangeMaxScaled);
	if (range < rangeMaxClamped) {
		return gameFxaaOut(rgbyM);
	}
	let lumaNW = FxaaLuma(gameFxaaTex(sampleCoordNW));
	let lumaSE = FxaaLuma(gameFxaaTex(sampleCoordSE));
	let lumaNE = FxaaLuma(gameFxaaTex(sampleCoordNE));
	let lumaSW = FxaaLuma(gameFxaaTex(sampleCoordSW));
	let lumaNS = lumaN + lumaS;
	let lumaWE = lumaW + lumaE;
	let subpixRcpRange = 1.0 / range;
	let subpixNSWE = lumaNS + lumaWE;
	let edgeHorz1 = (-2.0 * lumaM) + lumaNS;
	let edgeVert1 = (-2.0 * lumaM) + lumaWE;
	let lumaNESE = lumaNE + lumaSE;
	let lumaNWNE = lumaNW + lumaNE;
	let edgeHorz2 = (-2.0 * lumaE) + lumaNESE;
	let edgeVert2 = (-2.0 * lumaN) + lumaNWNE;
	let lumaNWSW = lumaNW + lumaSW;
	let lumaSWSE = lumaSW + lumaSE;
	let edgeHorz4 = (abs(edgeHorz1) * 2.0) + abs(edgeHorz2);
	let edgeVert4 = (abs(edgeVert1) * 2.0) + abs(edgeVert2);
	let edgeHorz3 = (-2.0 * lumaW) + lumaNWSW;
	let edgeVert3 = (-2.0 * lumaS) + lumaSWSE;
	let edgeHorz = abs(edgeHorz3) + edgeHorz4;
	let edgeVert = abs(edgeVert3) + edgeVert4;
	let subpixNWSWNESE = lumaNWSW + lumaNESE;
	var lengthSign = texelSize.x;
	let horzSpan = edgeHorz >= edgeVert;
	let subpixA = subpixNSWE * 2.0 + subpixNWSWNESE;
	if (!horzSpan) { lumaN = lumaW; }
	if (!horzSpan) { lumaS = lumaE; }
	if (horzSpan) { lengthSign = texelSize.y; }
	let subpixB = (subpixA * (1.0 / 12.0)) - lumaM;
	let gradientN = lumaN - lumaM;
	let gradientS = lumaS - lumaM;
	var lumaNN = lumaN + lumaM;
	let lumaSS = lumaS + lumaM;
	let pairN = abs(gradientN) >= abs(gradientS);
	let gradient = max(abs(gradientN), abs(gradientS));
	if (pairN) { lengthSign = -lengthSign; }
	let subpixC = clamp(abs(subpixB) * subpixRcpRange, 0.0, 1.0);
	var posB: vec2f;
	posB.x = posM.x;
	posB.y = posM.y;
	var offNP: vec2f;
	offNP.x = select(texelSize.x, 0.0, (!horzSpan));
	offNP.y = select(texelSize.y, 0.0, (horzSpan));
	if (!horzSpan) { posB.x += lengthSign * 0.5; }
	if (horzSpan) { posB.y += lengthSign * 0.5; }
	var posN: vec2f;
	posN.x = posB.x - offNP.x * 1.5;
	posN.y = posB.y - offNP.y * 1.5;
	var posP: vec2f;
	posP.x = posB.x + offNP.x * 1.5;
	posP.y = posB.y + offNP.y * 1.5;
	let subpixD = ((-2.0) * subpixC) + 3.0;
	var lumaEndN = FxaaLuma(gameFxaaTex(posN));
	let subpixE = subpixC * subpixC;
	var lumaEndP = FxaaLuma(gameFxaaTex(posP));
	if (!pairN) { lumaNN = lumaSS; }
	let gradientScaled = gradient * 1.0 / 4.0;
	let lumaMM = lumaM - lumaNN * 0.5;
	let subpixF = subpixD * subpixE;
	let lumaMLTZero = lumaMM < 0.0;
	lumaEndN -= lumaNN * 0.5;
	lumaEndP -= lumaNN * 0.5;
	var doneN = abs(lumaEndN) >= gradientScaled;
	var doneP = abs(lumaEndP) >= gradientScaled;
	if (!doneN) { posN.x -= offNP.x * 3.0; }
	if (!doneN) { posN.y -= offNP.y * 3.0; }
	var doneNP = (!doneN) || (!doneP);
	if (!doneP) { posP.x += offNP.x * 3.0; }
	if (!doneP) { posP.y += offNP.y * 3.0; }
	if (doneNP) {
		if (!doneN) { lumaEndN = FxaaLuma(gameFxaaTex(posN.xy)); }
		if (!doneP) { lumaEndP = FxaaLuma(gameFxaaTex(posP.xy)); }
		if (!doneN) { lumaEndN = lumaEndN - lumaNN * 0.5; }
		if (!doneP) { lumaEndP = lumaEndP - lumaNN * 0.5; }
		doneN = abs(lumaEndN) >= gradientScaled;
		doneP = abs(lumaEndP) >= gradientScaled;
		if (!doneN) { posN.x -= offNP.x * 12.0; }
		if (!doneN) { posN.y -= offNP.y * 12.0; }
		doneNP = (!doneN) || (!doneP);
		if (!doneP) { posP.x += offNP.x * 12.0; }
		if (!doneP) { posP.y += offNP.y * 12.0; }
	}
	var dstN = posM.x - posN.x;
	var dstP = posP.x - posM.x;
	if (!horzSpan) { dstN = posM.y - posN.y; }
	if (!horzSpan) { dstP = posP.y - posM.y; }
	let goodSpanN = (lumaEndN < 0.0) != lumaMLTZero;
	let spanLength = (dstP + dstN);
	let goodSpanP = (lumaEndP < 0.0) != lumaMLTZero;
	let spanLengthRcp = 1.0 / spanLength;
	let directionN = dstN < dstP;
	let dst = min(dstN, dstP);
	let goodSpan = select(goodSpanP, goodSpanN, directionN);
	let subpixG = subpixF * subpixF;
	let pixelOffset = (dst * (-spanLengthRcp)) + 0.5;
	let subpixH = subpixG * fxaaQualitySubpix;
	let pixelOffsetGood = select(0.0, pixelOffset, goodSpan);
	let pixelOffsetSubpix = max(pixelOffsetGood, subpixH);
	if (!horzSpan) { posM.x += pixelOffsetSubpix * lengthSign; }
	if (horzSpan) { posM.y += pixelOffsetSubpix * lengthSign; }
	return gameFxaaOut(gameFxaaTex(posM));
}
