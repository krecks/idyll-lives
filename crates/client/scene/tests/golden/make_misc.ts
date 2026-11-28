// Writes misc.json: values of the TS client's characters code (pose, outfit, seat fit) the Rust port is held to.
// Run from web/: `bun ../crates/client/scene/tests/golden/make_misc.ts`.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const WEB = new URL('../../../../../web/', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${WEB}public${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;
const dir = `${WEB}src/render/shared/characters`;
const { loadCharacterSet, loadStage } = await import(`${dir}/data.ts`);
const pose = await import(`${dir}/pose.ts`);
const outfit = await import(`${dir}/outfit.ts`);
const fit = await import(`${dir}/seatFit.ts`);
const set = await loadCharacterSet('http://localhost/assets/characters/rig.json');
const out: Record<string, unknown> = {};
const round = (a: ArrayLike<number>, step = 1) => Array.from({ length: Math.ceil(a.length / step) }, (_, i) => a[i * step]);

// Sampling and skinning: a walk and a sit, on the male and on the male child, placed, built, with an additive turn and a bigger head.
const NB = set.bones.length;
const child = await loadStage(set, set.bodies.get('male'), 'child');
const cases: Record<string, unknown> = {};
for (const [name, body] of [['male', set.bodies.get('male')], ['male.child', child], ['female', set.bodies.get('female')]] as const) {
  for (const [clipName, time] of [['walk', 0.37], ['sit', 0.9], ['jogAlong', 0.21]] as const) {
    const q = new Float32Array(NB * 4);
    const p = new Float32Array(3);
    pose.sampleClip(set, set.clips.get(clipName), time, q, p);
    const add = pose.makeAdditive(NB);
    pose.addRotation(add, set.bone.spine_02, 0, 1, 0, 0.3);
    pose.addLocal(add, set.bone.eye_l, 1, 0, 0, 0.1);
    pose.addRotation(add, set.bone.upperarm_l, 0, 0, 1, -0.2);
    const scratch = new pose.PoseScratch(NB);
    const out4 = new Float32Array(NB * 16);
    const rows = new Float32Array(NB * 12);
    const head = new Float32Array(3);
    const yaw = 0.7;
    const place = { x: 3.5, y: 0.2, z: -1.25, qx: 0, qy: Math.sin(yaw / 2), qz: 0, qw: Math.cos(yaw / 2), scale: 1.07, head: name.includes('child') ? 1.2 : undefined, build: 1.1, eyes: new Float32Array([0.004, 0.002, -0.001, 0.08]) };
    pose.skin(set, body, q, p, add, place, scratch, out4, 0, head, false);
    const headRows = new Float32Array(3);
    pose.skin(set, body, q, p, add, place, scratch, rows, 0, headRows, true);
    // Blend a second sample into the first, masked and not.
    const q2 = new Float32Array(NB * 4);
    const p2 = new Float32Array(3);
    pose.sampleClip(set, set.clips.get('idle'), 0.5, q2, p2);
    const qa = q.slice();
    const pa = p.slice();
    pose.blendInto(qa, pa, q2, p2, 0.37, null);
    cases[`${name}/${clipName}`] = { q: round(q), p: round(p), skin: round(out4), rows: round(rows), head: round(head), blended: round(qa), blendedP: round(pa) };
  }
}
out.pose = cases;

// Outfits.
const genders = ['male', 'female'];
const apps = [
  { body: '#5F86C9', skin: '#C08A64', hair: '#2B2320', hairStyle: 'short', height: 1, build: 1, top: 'top.tee', bottom: 'bottom.trousers', shoes: 'shoes.sneakers' },
  { body: '#E98A6B', skin: '#F1C9A5', hair: '#8A6237', hairStyle: 'none', height: 1, top: 'top.jacket', bottom: 'bottom.skirt', shoes: 'shoes.dress', bottomColor: '#5C3B3B', shoesColor: '#222222', eyes: '#4E7BA6', stage: 'elder' },
  { body: '#34405A', skin: '#6F4A32', hair: '#111111', hairStyle: 'afro', height: 1.05, top: 'top.suit', stage: 'adult' },
  {},
];
const outfits: unknown[] = [];
for (const [bn, body] of [['male', set.bodies.get('male')], ['female', set.bodies.get('female')], ['male.child', child]] as const) {
  for (const [ai, a] of apps.entries()) {
    for (const wear of outfit.WEARS) {
      for (const o of [0, 1, 2]) {
        const g = bn.startsWith('female') ? 'female' : 'male';
        const appearance = ai === 3 ? null : a;
        const fitO = wear === 'towel' || wear === 'swim' ? { chest: 1.2, hip: 0.9, knee: 0.5, neck: 1.45 } : undefined;
        const r = outfit.outfitFor(ai * 7 + 3, g, appearance, body, wear, fitO, o, ai === 2);
        const row = new Float32Array(36);
        outfit.writeOutfit(r, row, 0);
        outfits.push({ body: bn, ai, wear, outfit: o, params: r, row: Array.from(row) });
      }
    }
  }
}
out.outfits = outfits;
void genders;

// Seat fit.
const leg = { hy: 0.9, hz: -0.1, l1: 0.45, l2: 0.43, t0: 1.4, c0: 0.1 };
const lt = [0, 0];
fit.legTurn(leg, 0.05, 0.3, lt);
out.seatFit = { legTurn: lt, perch: [0, 0.3, 0.6].map((d) => fit.perch(leg, -0.1, d, 0.9)), feetDown: [0.02, 0.5, 0.7, 1.0].map((f) => fit.feetDown(leg, f, 0.05)), seatSize: fit.seatSize(1.3) };
// Face mixer: a sequence of calls and the pairs written.
const faceMod = await import(`${dir}/face.ts`);
const mixer = new faceMod.FaceMixer(set.morphs);
const state = new Float32Array(set.morphs.expressions);
const steps: number[][] = [];
const moods = ['happy', 'sad', 'angry', 'kiss', 'disgusted', 'laugh'];
for (let step = 0; step < 8; step++) {
  const s = step;
  mixer.begin();
  mixer.mood(moods[step % 6], 0.7, 0.95, 1.05);
  mixer.expression({ smile: 0.3 + 0.1 * s, frown: 0.2, smirk: 0.15 * (s - 2), wide: -0.4 + 0.2 * s, jaw: 0.1 * s, browUp: 0.3, browIn: 0.2, browDown: 0.1 * s, lidU: 0.5 - 0.3 * s, lidL: 0.4, gazeDown: 0, sneer: 0.2, press: 0.3 }, 0.93, 1.06);
  mixer.micro(1.7 * s + 0.4, 0.37, 1);
  mixer.settle(state, 0.4);
  mixer.eyes(0.3 * (s % 2), 0.2 * s - 0.3);
  mixer.viseme(10 + (step % 5), 0.8, 0.5);
  mixer.viseme(1, 0.6, 0.2);
  mixer.speaking(0.5);
  mixer.raw({ jawOpen: 0.05 });
  const o = new Float32Array(24 * 2);
  mixer.write(o, 0);
  steps.push(Array.from(o));
}
out.face = { steps };
// Stride: a start (gait phase) and a stop (the feet's steps), then the legs put (legPin) and baked (legBake).
const strideMod = await import(`${dir}/stride.ts`);
const body0 = set.bodies.get('male');
const sq = new Float32Array(NB * 4);
const sp0 = new Float32Array(3);
pose.sampleClip(set, set.clips.get('idle'), 0.3, sq, sp0);
const standAnkles = new Float32Array(6);
strideMod.ankles(set, body0, sq, sp0, standAnkles);
const on = new Float32Array(2);
const phase = strideMod.gaitPhase(set, body0, set.clips.get('walk'), standAnkles, on);
const walkQ = new Float32Array(NB * 4);
const walkP = new Float32Array(3);
pose.sampleClip(set, set.clips.get('walk'), 0.45, walkQ, walkP);
const walkAnkles = new Float32Array(6);
strideMod.ankles(set, body0, walkQ, walkP, walkAnkles);
const st = strideMod.newStride();
const fadeLen = strideMod.strideStop(st, set, body0, walkAnkles, standAnkles, 0.9, 0.25);
const stopState = { kind: st.kind, first: st.first, split: st.split, lift: Array.from(st.lift) };
const weights = [0, 0.3, 0.6, 0.9].map((w) => [strideMod.legWeight(st, 0, w), strideMod.legWeight(st, 1, w)]);
const addP = pose.makeAdditive(NB);
const place = new Float32Array([1.2, 0.1, -0.7, 0, Math.sin(0.4), 0, Math.cos(0.4), 1.05, 0.01, -0.02]);
const pinned: number[][] = [];
for (const w of [0.2, 0.5]) {
  strideMod.legPin(set, body0, st, w, sq, sp0, walkQ, walkP, addP, place);
  pinned.push(Array.from(addP.q), Array.from(st.from));
}
const qBaked = sq.slice();
strideMod.legBake(set, qBaked, addP);
const st2 = strideMod.newStride();
strideMod.strideStart(st2, 1, 0.05, 0.25);
const startState = { kind: st2.kind, first: st2.first, legs: st2.legs };
const addS = pose.makeAdditive(NB);
strideMod.legPin(set, body0, st2, 0.4, sq, sp0, walkQ, walkP, addS, place);
const legOut = new Float32Array(13);
strideMod.legPose(set, body0, walkQ, walkP, addS, 1, legOut);
out.stride = { standAnkles: Array.from(standAnkles), walkAnkles: Array.from(walkAnkles), phase, on: Array.from(on), fadeLen, stopState, weights, pinned, qBaked: Array.from(qBaked), addQ: Array.from(addP.q), startState, startAdd: Array.from(addS.q), startFrom: Array.from(st2.from), legOut: Array.from(legOut) };

// Actions: each tag on a spread of objects, heights and plates: the clips, hands and prop it gives.
const act = await import(`${dir}/actions.ts`);
const defs = ['', 'fridge', 'dartboard', 'pingPongTable', 'poolTable', 'stoveGas', 'plant', 'grill', 'barCart', 'dressingTable', 'telescope', 'microwave', 'dishwasher', 'firePit', 'massageTable', 'noticeBoard', 'busStop', 'piano', 'cello', 'postBox', 'kidsDesk', 'gloomy.journalDesk', 'letterbox', 'foodie.cookbookLectern', 'easel', 'kidsChalkboard', 'whiteboard', 'basketballHoop', 'yogaMat', 'punchingBag', 'fitnessGame1', 'sunrisePad', 'Mop', 'ironingBoard', 'laundryBasket', 'lawnMower', 'hoseReel', 'garden.herbs', 'garden.apple', 'garden.strawberries', 'garden.tomatoes', 'raisedBed', 'greenhouse', 'kind.songbirdFeeder', 'bonsai', 'loner.bonsaiBench', 'grandfatherClock', 'fountainTown', 'garden.roses', 'trainTable', 'toyBox', 'outgoing.videoCallNook', 'phoneBooth', 'loner.shortwaveRadio', 'kind.givingJar', 'wallCabinet', 'parkBench', 'wineFridge', 'vendingDrink', 'stoolCounter', 'drinkingFountain', 'shower'];
const plates = ['', 'mealPlate', 'sandwich', 'smoothie', 'iceCream', 'babyBottle', 'hotDog'];
const actions: unknown[] = [];
for (const tag of Object.keys(act.ACTIONS)) {
  const a = act.ACTIONS[tag];
  for (const def of defs) {
    for (const height of ['shower', 'harvest'].includes(tag) ? [1.12, 1.4, 1.75] : [1.5]) {
      for (const plate of ['eat', 'cuddle'].includes(tag) ? plates : ['']) {
        for (const carried of tag === 'eat' ? [false, true] : [false]) {
          const stand = typeof a.stand === 'function' ? a.stand(def, height) : a.stand;
          const sit = typeof a.sit === 'function' ? a.sit(def) : a.sit;
          const upper = typeof a.upper === 'function' ? a.upper(def) : a.upper;
          const hands = typeof a.hands === 'function' ? a.hands(def) : a.hands;
          const prop = typeof a.prop === 'function' ? a.prop(def, plate, false, carried) : a.prop;
          actions.push({ tag, def, height, plate, carried, stand: stand ?? null, sit: sit ?? null, upper: upper ?? null, hands: hands ?? null, between: a.between ?? null, prop: prop ? prop.key : null });
        }
      }
    }
  }
}
out.actions = actions;
out.stepIn = Object.fromEntries(Object.entries(act.STEP_IN).map(([k, v]) => [k, JSON.parse(JSON.stringify(v))]));
out.stepInCount = Object.keys(act.STEP_IN).length;

// Rig helpers: rotationOf of matrices, bindY of a body's bones, speaking, wrapAngle, splitKey.
const rigMod = await import(`${dir}/rig.ts`);
const mats = [
  [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 3, 4, 5, 1],
  [0.8, 0.6, 0, 0, -0.6, 0.8, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
  [0, 0, 1, 0, 0, 1, 0, 0, -1, 0, 0, 0, 1, 2, 3, 1],
  [-2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1],
  [0.36, 0.48, -0.8, 0, -0.8, 0.6, 0, 0, 0.48, 0.64, 0.6, 0, 0, 0, 0, 1],
  [0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
];
const rot = { qx: 0, qy: 0, qz: 0, qw: 1 };
out.rig = {
  rotations: mats.map((m) => (rigMod.rotationOf(Float32Array.from(m), rot), [rot.qx, rot.qy, rot.qz, rot.qw])),
  bindY: ['male', 'female', 'male.child'].map((bn) => Array.from({ length: NB }, (_, b) => rigMod.bindY(set.bodies.get(bn).inverseBind, b))),
  speaking: [[0, 1, 3], [3, 1, 4.5], [3, 2, 4.5], [7, 2, 100], [2, 3, 5]].map(([p, r, t]) => rigMod.speaking(p, r, t)),
  wrap: [0, 4, -4, 7, 10, -10, 3.2].map((a) => rigMod.wrapAngle(a)),
  split: ['a:b', 'abc:d:e', 'noColon'].map((k) => rigMod.splitKey(k)),
  heights: [undefined, 0.5, 1.3, NaN].map((h) => [rigMod.clampHeight(h), rigMod.clampBuild(h)]),
};

// Body language: a bearing eased over a few frames for five emotions.
const bl = await import(`${dir}/bodyLanguage.ts`);
const bearingState = new Float32Array(bl.BEARING_FLOATS);
out.bearing = ['sad', 'happy', 'angry', '', 'tense'].map((emotion, n) => {
  const addB = pose.makeAdditive(NB);
  for (let k = 0; k < 3; k++) bl.bearing(bearingState, emotion, { posture: 1, arms: 0.8, head: 0.6 + 0.1 * n }, 0.3 + 0.1 * k, 0.7, 0.2, addB, set.bone);
  return { state: Array.from(bearingState), add: Array.from(addB.q) };
});

// Measures: outfitFit, lyingPose (+ the quilt draped over it), measureLegs, measureSit.
const measureMod = await import(`${dir}/measure.ts`);
const blanketMod = await import(`${dir}/blanket.ts`);
const kit = { set, qA: new Float32Array(NB * 4), pA: new Float32Array(3), add: pose.makeAdditive(NB), scratch: new pose.PoseScratch(NB) };
const sampleOf = (a: ArrayLike<number>, n = 60) => {
  const step = Math.max(1, Math.floor(a.length / n));
  return { step, sample: Array.from({ length: Math.ceil(a.length / step) }, (_, i) => a[i * step]) };
};
const measures: unknown[] = [];
for (const bn of ['male', 'female', 'male.child']) {
  const body = set.bodies.get(bn);
  const base = set.bodies.get(body.family);
  const lyings = ['lie', 'lieCurl'].map((clip, n) => {
    const l = measureMod.lyingPose(kit, body, clip);
    const q = blanketMod.quiltGeometry(l.positions, l.chestZ, l.feetZ, n === 0 ? undefined : 0.1, n === 0 ? undefined : 0.2, n === 0);
    const ps = sampleOf(q.positions);
    const us = sampleOf(q.uvs);
    return {
      chestZ: l.chestZ, feetZ: l.feetZ, neckZ: l.neckZ, count: l.positions.length, ...sampleOf(l.positions),
      quilt: { footZ: q.footZ, toeZ: q.toeZ, topZ: q.topZ, positions: q.positions.length, indices: q.indices.length, pstep: ps.step, psample: ps.sample, ustep: us.step, usample: us.sample, isum: q.indices.reduce((a: number, b: number) => a + b, 0) },
    };
  });
  const legs = measureMod.measureLegs(kit, body);
  const sits: Record<string, unknown> = {};
  for (const key of ['sit', 'sitFloor', 'sitGround']) if (set.clips.get(key)) sits[key] = measureMod.measureSit(kit, body, key);
  measures.push({ fit: measureMod.outfitFit(set, base), lying: lyings, legs: Object.fromEntries(legs), sit: sits });
}
const tint = new Float32Array(3);
blanketMod.quiltTint('#E7E0D4', tint, 0);
measures.push({}, {}, { tint: Array.from(tint) });
out.measure = measures;

// Cuddles: the grown-up's pose, the cradle's points, a baby carried and laid on the pad.
const cuddleMod = await import(`${dir}/cuddles.ts`);
const rigOf = (bn: string, yaw: number, reach: number, hold: number, feeding: boolean, cuddleT: number) => {
  const r = {
    body: set.bodies.get(bn), scale: 1.02, yaw, reachW: reach, holdW: hold, feeding, cuddleT, seed: 0.4,
  } as unknown as Record<string, unknown>;
  return r as never;
};
const holderRig = rigOf('male', 0.8, 0.7, 0.9, true, 0.5);
const babyRig = rigOf('male.child', 0.1, 0, 0, false, -1);
(holderRig as { seed: number }).seed = 0.2;
const addC = pose.makeAdditive(NB);
cuddleMod.cuddlePose(addC, set.bone, holderRig, 1.3);
const tC = new Float32Array(NB * 3).map((_, k) => Math.sin(k * 0.37));
const cC = new Float32Array(6);
cuddleMod.writeCradle(set.bone, tC, cC, 1, holderRig);
const qC = new Float32Array(12);
const plC = { x: 1, y: 0.5, z: -2, qx: 0, qy: Math.sin(0.3), qz: 0, qw: Math.cos(0.3), scale: 1 };
(babyRig as { size: number }).size = 1;
cuddleMod.cradled(plC, qC, cC, babyRig, holderRig, 1, 0.6);
const cradledOut = [plC.x, plC.y, plC.z, plC.qx, plC.qy, plC.qz, plC.qw];
const crib = { def: 'crib', rot: 1, cx: 2, cz: 3 };
const plP = { x: 1, y: 0.5, z: -2, qx: 0, qy: Math.sin(0.3), qz: 0, qw: Math.cos(0.3), scale: 1 };
cuddleMod.onPad(plP, qC, babyRig, crib);
out.cuddles = { add: Array.from(addC.q), cradle: Array.from(cC), cradled: cradledOut, pad: [plP.x, plP.y, plP.z, plP.qx, plP.qy, plP.qz, plP.qw] };

// Props: placeHand for every prop on synthetic hands, and placeProp.
const propsMod = await import(`${dir}/props.ts`);
const palms = Float32Array.of(0.31, 1.02, 0.22, -0.28, 0.98, 0.25);
const quats = Float32Array.of(0.1, 0.7, 0.2, 0.67, -0.3, 0.5, 0.1, 0.8);
const headP = Float32Array.of(0, 1.55, 0.05);
const headQ = Float32Array.of(0, 0.2, 0, 0.98);
const aimP = Float32Array.of(0.1, 0.95, 0.4);
const handsOut: Record<string, unknown> = {};
for (const [name, p] of Object.entries(act.PROPS) as [string, never][]) {
  handsOut[name] = [0, 1, 2].map((variant) => {
    const hands = { palms, quats, head: headP, yaw: 0.4 + 0.5 * variant, floorY: 0, scale: 1 + 0.05 * variant, size: variant === 0 ? 1 : 0.8, ball: { clip: 'hoopShot172', t: 1.8, rim: Float32Array.of(1, 2.9, 2), feet: Float32Array.of(0, 0) }, aim: variant === 1 ? undefined : aimP, headQ };
    const m = new Float32Array(32);
    propsMod.placeHand(m, 1, p, hands);
    return m.slice(0, 16).some((v) => v !== 0) || m.slice(16).some((v) => v !== 0) ? Array.from(m.slice(16)) : null;
  });
}
const pm = new Float32Array(32);
propsMod.placeProp(pm, 1, 1, 2, 3, 0.7, 0.9);
out.props = { hands: handsOut, placeProp: Array.from(pm.slice(16)) };

// Identity: faces from ids and what writeIdentity puts for them.
const idMod = await import(`${dir}/identity.ts`);
const identity: unknown[] = [];
for (const id of [0, 7, 12345]) {
  for (const bn of ['male', 'male.child', 'female']) {
    const body = set.bodies.get(bn);
    const face = idMod.faceOf(undefined, id);
    const o = new Float32Array(16 * 2);
    const eyes = new Float32Array(4);
    idMod.writeIdentity(set.morphs, body, face, o, 0, eyes);
    identity.push({ id, body: bn, face, out: Array.from(o), eyes: Array.from(eyes) });
  }
}
out.identity = identity;
writeFileSync(new URL('./misc.json', import.meta.url).pathname, JSON.stringify(out));
console.log('misc.json', Object.keys(out));
