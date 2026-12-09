Recorded once from the earlier client; now the Rust code's pinned output. After an intended change, re-record them
with `BLESS=1 cargo nextest run -p client-scene` and review the diff.

Blessed: `birds.snap`, `buildFx.snap`, `cars.json` (`meshes`), `recorded/birds.json` (`parts`) and
`recorded/residents.json` (the matrix outputs); the rest of the recorded files are the cases' inputs.

Not blessed (their tests hold the code to them within a tolerance, the earlier client's float32 or summing order, so a
re-record would not reproduce them): `clips.json`, `misc.json`, `residents.json`, `recorded/math.json`,
`recorded/modelParts.json`, `recorded/imageProcessing.json`, and `cars.json` apart from `meshes`.
