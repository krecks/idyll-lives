# Clean-room spec: mesh primitives and vertex-array helpers (`model_parts_a.rs`, `model_parts_b.rs`)

Crate `client-scene`, files `crates/client/scene/src/model_parts_a.rs` and `model_parts_b.rs`. The matrix helpers these
call (`rotation_y`, `rotation_z`, `translation`, `multiply`, `transform_point`, `transform_normal`, `compose`, ...)
live in `math.rs` and are specified in `math.md`: build this area after math.

Everything else in the two files is the game's own and stays as it is: `Floats`, `VData`, `copy_data`, `vdata`,
`round32`, `or`, `rounded_box_data`, `lathe_data`, `blob_data`, `push_tri`, `has_uvs`, `transpose`, `noise3`, and all
of `model_parts_b.rs` except `hex_color` (`box_project_uvs`, `part_data`, `part_box`, `mirror_surface`,
`file_mirror`, `resize_*`, `data_box`, `fit_into`, `rest_normals`, `restyled_data`, `glow_data`).

## Shared conventions

- Game space: left-handed, y up, metres. Matrices: 16 floats, row vectors (a point times the matrix), translation at
  12, 13, 14 (see `math.md`).
- Vertex arrays as in `VData`: positions xyz, normals xyz, UVs uv, colours rgba, tangents xyzw (w the handedness),
  `indices` three per triangle (`u32`).
- **Front faces**: for a triangle (a, b, c), the vector `(a - b) × (c - b)` points out of the surface, i.e. along the
  vertex normals. Every builder below emits all its non-degenerate triangles this way (checked on the current code: 0
  triangles against the normal for cylinder, cone, sphere, torus, capsule, icosphere). `push_tri` and the finish
  shaders rely on it.
- **Azimuth**: on the y axis, "angle θ" below means the point `(r cos θ, y, -r sin θ)`, i.e. `(r, y, 0)` turned by
  `math::rotation_y(θ)`. θ = 0 is +x, θ = π/2 is -z. (The capsule is the exception, see there.)
- Builders return 64-bit arrays (`Floats::F64`, via `vdata(.., false)`), positions and normals only, no UVs/colours.
- Argument defaults follow JavaScript's `x || d`: a 0 or NaN argument takes the default (`or` in the file). Counts
  are converted with `js::to_int32` after defaulting.
- Seams: rings repeat their first vertex as their last (θ = 0 and θ = 2π both emitted), so ring length is
  `tessellation + 1`.

## Derived items to rewrite (`model_parts_a.rs`)

### `transform_arrays` (private), `transform_data`, `bake_data`

`pub fn transform_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData`,
`pub fn bake_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData`. Callers: `model_parts_b::part_data`
(bake), `fit_into` (transform), `client-render` `assets/model.rs`, `lot.rs`.

- Positions: each xyz through `transform_point(m, ..)` (full affine, divided by w when w ≠ 0), written back in the
  array's own precision (`Floats::set`).
- Normals (stride 3) and tangents (stride 4, only xyz touched, w kept): through `transform_normal(m, ..)`, i.e. the
  upper 3x3 of `m` itself — **not** the inverse transpose. `transform_data` leaves them unnormalised; `bake_data`
  normalises each with `normalize3`.
- If `determinant(m) < 0` (a mirroring matrix) every triangle's winding is reversed with `flip_faces`, so front faces
  stay front.
- Missing normals/tangents are skipped. Returns its argument.

Vector (current code): a 3-segment `cylinder_data(1,1,1,3)` through
`m = [2,0,0,0, 0,1,0,0, 0,0,-1,0, 1,2,3,1]` (det -2): vertex 0 position (2, 1.5, 3), normal (2, 0, 0) for
`transform_data`, (1, 0, 0) for `bake_data`; indices `[0,4,1, 5,1,4]` become `[0,1,4, 5,4,1]`.

### `flip_faces<T>(indices: &mut [T])`

Swaps the 2nd and 3rd index of every complete triple; a trailing partial triple is left. `[0..7)` →
`[0,2,1, 3,5,4, 6]`. Callers: `transform_arrays`, `client-render` `lot.rs`.

### `merge_data` (deleted)

It had no callers anywhere in the workspace and was deleted in X-03; do not re-create it.

### `compute_normals(positions: &[f64], indices: &[u32], normals: &mut Vec<f64>)`

Smooth vertex normals by the plain (unweighted) mean of unit face normals ("Gouraud" averaging):

- grows `normals` to `positions.len()` if shorter, zeroes the first `positions.len()` entries;
- for each triangle (v1, v2, v3): face normal `(p1 - p2) × (p3 - p2)` normalised (a zero-length one stays zero), added
  to all three vertices;
- then every vertex sum normalised (zero stays zero).

So the face normal follows the front-face rule above. Callers: `blob_data`, `model_parts_b::restyled_data`,
`client-render` `assets/model.rs` (files without normals). Oracle: `modelParts.json` `computeNormals` (tolerance
1e-5). Vector: positions `(0,0,0),(1,0,0),(0,0,1),(0,1,0)`, indices `[0,1,2, 0,3,1]` → normals
`(0,√½,√½), (0,√½,√½), (0,1,0), (0,0,1)`.

### `cylinder_data(height, diameter_top, diameter_bottom, tessellation) -> VData`

A capped cylinder / truncated cone on the y axis, centred on the origin. Callers: `part_data` (Cylinder, Cone).

- Defaults: height 2; a diameter of exactly 0 stays 0 but any NaN diameter becomes 1; tessellation 24. Then a zero
  diameter is replaced by 1e-5 m (an output-visible value: a cone keeps a tiny top cap, see the vector), so both caps
  always exist.
- Vertices, in order (t = tessellation, radii r = d/2):
  1. side, bottom ring (y = -h/2, radius r_bottom), j = 0..=t at azimuth 2πj/t;
  2. side, top ring (y = +h/2, radius r_top), same azimuths;
     side normals: the true surface normal of the cone frustum at that azimuth (radial direction tilted up by the
     slope `(r_bottom - r_top) / h`), unit length;
  3. bottom cap: centre (0, -h/2, 0), then rim j = 0..=t; all normals (0,-1,0);
  4. top cap: centre (0, +h/2, 0), then rim j = 0..=t; all normals (0,1,0).
  Count `2(t+1) + 2(t+2)`.
- Triangles: for each side quad j = 0..t-1 two triangles (bottom j, top j, bottom j+1), (top j+1, bottom j+1, top j);
  then the bottom fan (centre, rim i+1, rim i... ordered so front faces point down), then the top fan (front up).
  Count `4t`. Exact order: `modelParts.json` `cylinders`.
- Vectors: `cylinder_data(1,1,1,8)`: 38 vertices, 32 triangles, first indices `[0,9,1, 10,1,9, 1,10,2, 11,2,10]`,
  last `[28,36,35, 28,37,36]`; v1 = (0.353553391, -0.5, -0.353553391), n (0.707106781, 0, -0.707106781); v19 (bottom
  cap rim 0) = (0.5,-0.5,0) n (0,-1,0). `cylinder_data(0.5,0,1,16)` (cone): 70 vertices, v0 n = (0.707110317,
  0.707103246, 0); v69 = (0.000005, 0.25, 0). `cylinder_data(1.2,0.4,1,8)`: v0 n = (0.970142500, 0.242535625, 0);
  v37 = (0.2, 0.6, 0). `cylinder_data(0,0,0,0)`: 102 vertices, 96 triangles, radius 5e-6, y ±1.

### `sphere_data(diameter_x, diameter_y, diameter_z, segments) -> VData`

A UV (latitude/longitude) ellipsoid. Callers: `part_data` (Sphere), `sky_map.rs` (the sky dome, **depends on the
exact vertex grid**), `client-render` `contents.rs` (the mould's film).

- Defaults: diameters 1, segments 32. Radii `rx, ry, rz` = diameters / 2.
- Grid: `rows = segments + 3` (k = 0..rows-1), `columns = 2(segments + 2) + 1` (c = 0..columns-1); row-major, row 0
  first. With `Z = segments + 2`, `Y = 2Z`: polar angle φ = πk/Z from +y, azimuth θ = 2πc/Y.
  Unit direction `u = (sin φ cos θ, cos φ, -sin φ sin θ)`; position `(u.x rx, u.y ry, u.z rz)`; normal = normalise
  `(u.x / rx, u.y / ry, u.z / rz)` (the ellipsoid's true normal). Row 0 is all (0, ry, 0), the last row all
  (0, -ry, 0); column `columns-1` repeats column 0.
  `sky_map.rs` asserts `SKY_ROWS = segments + 3`, `SKY_COLUMNS = 2(segments+2)+1` and each vertex's direction against
  its own (row, col) to 1e-6.
- Triangles: for each pair of rows (k-1, k), for c = 0..Y-1, with a = (k-1, c), b = (k, c):
  (a, a+1, b), (b, a+1, b+1). Pole rows give degenerate triangles (kept). Count `2·Y·(rows-1)`.
- The current code builds the direction from f32-rounded rotation matrices; computing it in f64 directly is fine
  (differences ≲ 1e-7, inside every tolerance).
- Vectors: `sphere_data(1,1,1,2)`: 45 vertices (5 rows × 9), 64 triangles, first `[0,1,9, 9,1,10, 1,2,10, 10,2,11]`,
  last `[34,35,43, 43,35,44]`; row 1 (v9..v17): (0.353553,0.353553,0), (0.25,0.353553,-0.25), (0,0.353553,-0.353553),
  (-0.25,..,-0.25), (-0.353553,..,0), (-0.25,..,0.25), (0,..,0.353553), (0.25,..,0.25), (0.353553,..,0); row 2
  (equator) the same at radius 0.5, y 0. `sphere_data(0.5,0.2,0.8,6)`: 153 vertices, 256 triangles, box
  ±(0.25, 0.1, 0.4), v76 = (-0.25, 0, 0) n (-1,0,0).

### `torus_data(diameter, thickness, tessellation) -> VData`

Callers: `part_data` (Torus). Defaults 1, 0.5, 16. The ring lies in the xz plane round the y axis.

- (t+1) × (t+1) vertices, outer index i major. Ring i's tube centre is at distance `diameter/2` in direction
  `(cos α, 0, -sin α)`, α = 2πi/t - π/2 (so i = 0 is +z, i = t/4 is +x). Tube vertex j at angle β = π + 2πj/t
  round that centre: offset `cos β · thickness/2` along the outward radial direction and `sin β · thickness/2` along y
  (j = 0 the innermost point, j = t/4 the bottom). Normal: `(cos β along radial, sin β along y)`, unit.
- Triangles: for **every** (i, j) including i = t and j = t, with i' = (i+1) mod (t+1), j' = (j+1) mod (t+1):
  (i·s+j, i·s+j', i'·s+j), (i·s+j', i'·s+j', i'·s+j), s = t+1. The wrap-round ones join coincident seam rows and are
  degenerate (kept). Count `2(t+1)²`.
- Vectors: `torus_data(1,0.3,6)`: 49 vertices, 98 triangles, first `[0,1,7, 1,8,7, 1,2,8, 2,9,8]`, last
  `[48,42,6, 42,0,6]`; v0 = (0,0,0.35) n (0,0,-1); v1 = (0,-0.129903811,0.425) n (0,-0.866025404,-0.5);
  v24 = (0,0,-0.65). `torus_data(1,0.3,4)` ring 1 (v5..v9): (0.35,0,0), (0.5,-0.15,0), (0.65,0,0), (0.5,0.15,0),
  (0.35,0,0).

### `capsule_ring` (private), `capsule_data(height, radius, tessellation, cap_subdivisions) -> VData`

An upright capsule (a cylinder with hemispherical ends) on y, centred, total height `height` tip to tip. Callers:
`part_data` (Capsule, always tessellation 16, caps 6).

- Defaults: height 1 (then at least 0), radius 0.25 (at least 0), radial = to_int32(max(tessellation or 16, 3)),
  caps = to_int32(max(cap_subdivisions or 6, 1)). Two body rows (fixed).
- Rings of (radial + 1) vertices, **this shape's azimuth**: vertex x at θ = 2πx/radial is `(R sin θ, y, R cos θ)` (x = 0
  is +z, then towards +x). Rows from top to bottom, `2·caps + 3` of them, half = (height - 2·radius)/2:
  1. top hemisphere, caps + 1 rows, latitude a from π/2 (the tip: R = 0, y = half + radius) down to 0 (y = half,
     R = radius) in equal steps; normal `(cos a sin θ, sin a, cos a cos θ)`;
  2. body, 2 rows at y = 0 and y = -half, R = radius, normal horizontal `(sin θ, 0, cos θ)`;
  3. bottom hemisphere, caps rows, a from -π/(2·caps) down to -π/2 (the bottom tip), y = -half + radius sin a.
- Triangles: build, column x = 0..radial-1 outer, row y inner (0..2·caps+1), the quad (row y col x, row y+1 col x,
  row y+1 col x+1, row y col x+1) as (i1, i2, i4), (i2, i3, i4); then reverse the **whole** index list. Count
  `2·radial·(2·caps+2)`. Exact order: `modelParts.json` `capsules`.
- Vectors: `capsule_data(1,0.25,4,2)`: 35 vertices (7 rows × 5), 48 triangles; first indices
  `[29,34,33, 29,33,28, 24,29,28, 24,28,23]`, last `[1,6,5, 1,5,0]`; rows' first vertices (0,0.5,0), (0,0.4268,0.1768),
  (0,0.25,0.25), (0,0,0.25), (0,-0.25,0.25), (0,-0.4268,0.1768), (0,-0.5,0); row 3 = (0,0,0.25), (0.25,0,0),
  (0,0,-0.25), (-0.25,0,0), (0,0,0.25). `capsule_data(0.9,0.12,16,6)`: 255 vertices, 448 triangles, first
  `[237,254,253, 237,253,236, ...]`, box ±(0.12, 0.45, 0.12).

### `ico_sphere_data(radius, subdivisions) -> VData`

A geodesic (subdivided icosahedron) sphere, unindexed (every triangle has its own three vertices; `indices` is
0, 1, 2, ...). Callers: `blob_data` only (which welds by position, so only the shape matters there).

- Defaults radius 1, subdivisions 4. Base solid: the regular icosahedron with vertices at the cyclic permutations of
  (0, ±1, ±φ), φ the golden ratio (the textbook construction), normalised to the unit sphere.
- The 20 base faces and the corner order within each are those recorded in the fixture: `modelParts.json`
  `icospheres[0]` (radius 0.5, subdivisions 1) lists the 60 vertices = the 20 faces' corners in order (×0.5). Read the
  face table from there (or from the vector below).
- Each face (c0, c1, c2) is split into s² triangles on the barycentric grid: for i2 = 0..s-1, i1 = 0..s-1-i2, the
  point P(i1, i2) = normalise(lerp(lerp(c0, c2, i2/s), lerp(c1, c2, i2/s), i1/(s - i2))), with P(·, s) = c2; emit
  (P(i1,i2), P(i1+1,i2), P(i1,i2+1)) and, if i1 + i2 + 1 < s, (P(i1+1,i2), P(i1+1,i2+1), P(i1,i2+1)).
  Position = P·radius, normal = P.
- Vectors: `ico_sphere_data(1,1)`: 60 vertices, 20 triangles, v0 = (-0.525731112, 0.850650808, 0), v1 =
  (-0.850650808, 0, -0.525731112), v2 = (0, 0.525731112, -0.850650808), v30 = (0.525731112,-0.850650808,0),
  v58 = (0.850650808,0,0.525731112), v59 = (0.525731112,0.850650808,0). `ico_sphere_data(0.5,2)`: 240 vertices; v1 =
  (-0.404508497, 0.25, -0.154508497).

### `normalize3(v: &mut [f64]) -> &mut [f64]`

Unit length in place; a vector of length exactly 0 **or exactly 1** is returned untouched (bit-exactness only).
Else multiply by `1/len`. (3,0,4) → (0.6000000000000001, 0, 0.8). Callers: many in both files.

### `determinant(m: &[f64]) -> f64`

The ordinary 4×4 determinant (cofactor expansion; any exact method). Callers: `transform_arrays` (mirror test),
`client-render` `assets/model.rs` (mirror test, `|det|` as a size measure). Vectors: identity 1;
`[2,0,0,0, 0,1,0,0, 0,0,-1,0, 1,2,3,1]` -2; `[2,1,0,3, 0,1,4,1, 1,0,2,0, 3,1,1,5]` 14; a rotation with translation 1.
Tolerance 1e-12 relative; the sign must be exact for exact inputs.

## Derived item to rewrite (`model_parts_b.rs`)

### `hex_color(hex: &str) -> [f64; 3]`

`"#rrggbb"` → three channels in 0..1 (byte / 255, sRGB as written). Anything whose UTF-16 length is not 7 or that does
not start with `#` → black. Each pair is read like JavaScript's `parseInt(pair, 16)` (`js::parse_int`): leading hex
digits only, so `"9z"` is 9 and a pair with no hex digit is NaN. Callers: `part_data`, `restyled_data`, `glow_data`,
`client-render` `lot.rs`, `movers.rs`, `client-app` `lot_view.rs`.
Vectors: `#ff8000` → (1, 0.5019607843137255, 0); `#FFFFFF` → (1,1,1); `#12ab9z` → (0.0705882…, 0.6705882…,
0.0352941…); `ff8000`, `#fff`, `#00000000` → (0,0,0).

## Tests that check this area

```
M1_RUN=local cargo nextest run -p client-scene -E 'test(/model_parts|sky_map/)'
M1_RUN=local cargo nextest run -p client-render            # lot.rs, assets/model.rs, contents.rs users
M1_RUN=local cargo nextest run -p client-render --ignored -E 'test(sampled_models_read_as_the_ts_loader_reads_them)'  # needs `cargo assets` copies
```

- `model_parts_a` tests `cylinders_and_cones`, `spheres`, `tori`, `capsules`, `icospheres_and_their_normals`: the
  builders against `tests/golden/babylon/modelParts.json` (frozen output of the old renderer; positions/normals to 1e-5,
  **indices exactly**).
- `model_parts_b` tests `primitive_parts_match_the_babylon_renderer` (24 parts through `part_data`, all LODs, positions,
  normals, UVs, colours, indices) and `mirror_faces`.
- `sky_map` tests (sphere grid).
- `client-render/tests/assets.rs` `sampled_models_read_as_the_ts_loader_reads_them` (ignored by default) compares the
  model loader's arrays **bit for bit** by FNV hash with `ts-loader.json`; it goes through `transform_data` and
  `compute_normals`. Bit-identity there needs positions through `transform_point` and normals through
  `transform_normal` exactly as `math.md` specifies, with the f32 store. If it differs only in the last bits, it may be
  re-baselined (it has no other user than this check).

## What must stay identical vs may change

- **Must stay**: `sphere_data`'s grid layout (the sky dome reads it by row and column); the front-face rule for every
  builder; `transform_*` using `m`'s own 3×3 for normals (not the inverse transpose; `rest_normals` does its own
  inverse transpose on top) and flipping winding on det < 0; `hex_color`'s accept/reject rules.
- **Should stay** (cheapest check: the frozen fixture passes unchanged): vertex and index order of every builder.
  Nothing persisted or saved depends on them; part meshes are built at load time. If a clean method cannot reproduce
  the order of `cylinder`, `torus`, `capsule` or `icosphere`, replace those fixture comparisons by invariant tests
  (vertex/triangle counts above, front-face rule, positions on the analytic surface to 1e-6, unit normals, bounds) and
  have the owner look at a furnished lot: shading may move by a seam, bounds (`part_box`) must not change by more than
  1e-6 m.
- Floating error: 1e-5 absolute (the fixtures' tolerance) everywhere; 1e-6 for the sphere grid directions.
