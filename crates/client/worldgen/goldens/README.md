Recorded once from the earlier client; now the Rust code's pinned output, which the tests hold it to (most to the bit;
`world::tests::same` within 1e-9, as `GOLDEN_EXACT=1` turns off). After an intended change, re-record them from the
Rust code with `BLESS=1 cargo nextest run -p client-worldgen --features slow-tests` and review the diff (`src/bless.rs`
writes each part a test compares; a rewritten file has its keys sorted).

Not re-recorded that way, so changed by hand if ever needed: `routes.json` (the country router's and the motorway's
calls as the earlier generator made them, compared call by call), `town_drafts.json` (the worlds the tests start
from), `editor.json`'s `build.*.hash` (only its uses part is compared) and `places.json`'s `lotNames[].taken`
(compared as a set). The inputs each file holds for its tests stay as recorded.
