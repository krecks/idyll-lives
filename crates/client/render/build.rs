//! The WGSL build (RUST-PLAN.md 3, R-03): every file under `src/wgsl/` assembled by a small `#include` and `#if`
//! step, and the pipeline table generated from the `//@` lines the files carry, into `$OUT_DIR/pipelines.rs`
//! (`src/pipelines.rs` includes it).
//!
//! In a WGSL file:
//! - `#include "lib/x.wgsl"` (a path under `src/wgsl/`): the file once per module, wherever it is asked for again.
//! - `#if A`, `#if !A`, `#if A || B`, `#if A && !B` (`&&` binds tighter), `#elif …`, `#else`, `#endif`: defines are
//!   names, on or off. Each module gets `PASS_COLOR` | `PASS_PREPASS` | `PASS_SHADOW` | `PASS_POST` |
//!   `PASS_COMPUTE`, `VERTEX_<LAYOUT>`, `CUTOUT` for a cut-out surface, and the row's `defines=`.
//! - `//@ pipeline <name> passes=main,mirror,prepass,sun,lamp [vertex=static|house|terrain|lines|none]
//!   [blend=opaque|alpha|premul|add|none] [cull=back|none] [depth=write|test|always|far] [target=hdr|ldr|canvas]
//!   [layout=scene|post|lines] [defines=A,B] [bias=<constant>,<slope>] [cutout] [lines] [later] [dev]`: one row a
//!   pass (`bias`: towards the eye in the colour passes, depth steps and slope; decals, glows). `post` is a pass too
//!   (a full-screen draw to `target`, no depth). `later`: not in the first view's set. `dev`: only with the `dev`
//!   feature (the line-list debug pipelines).
//! - `//@ compute <name> entry=<fn> [layout=compute|auto] [defines=A,B]` (`auto`: the layout the entry point's own
//!   bindings make, for a step with tables of its own: the cull's).
//!
//! A file without `//@` lines is a library. Every file must also assemble and validate alone (the test does).
//! A planned file that is not written yet stands in as `lib/standin*.wgsl` with its planned rows (`PLANNED`), so the
//! table's count and the creation times cover the whole matrix from the start; the file's own lines win once it is
//! there.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// The pipelines of the files not written yet (RUST-PLAN.md 2.1, 3; owners in 8.3). Estimates: the owner's file
/// replaces its rows.
const PLANNED: &[(&str, &str, &str)] = &[
    // (file, stand-in, rows)
    (
        "cull.wgsl",
        "lib/standin_compute.wgsl",
        "
        //@ compute cull entry=main
        //@ compute compact entry=main defines=COMPACT
        //@ compute reset entry=main defines=RESET",
    ),
    (
        "skin.wgsl",
        "lib/standin_compute.wgsl",
        "
        //@ compute skin entry=main defines=SKIN",
    ),
    (
        "grass_cull.wgsl",
        "lib/standin_compute.wgsl",
        "
        //@ compute grass_cull entry=main defines=GRASS",
    ),
    (
        "surface.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline house passes=main,mirror,prepass,sun,lamp vertex=house
        //@ pipeline house_preview passes=main,mirror vertex=house defines=PREVIEW later
        //@ pipeline object passes=main,mirror,prepass,sun,lamp
        //@ pipeline object_cutout passes=main,mirror,prepass,sun,lamp cutout cull=none
        //@ pipeline glass passes=main,mirror blend=alpha cull=none
        //@ pipeline glow passes=main,mirror blend=add
        //@ pipeline film passes=main blend=alpha later",
    ),
    (
        "resident.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline resident_body passes=main,mirror,prepass vertex=none
        //@ pipeline resident_cloth passes=main,mirror,prepass vertex=none
        //@ pipeline resident_shell passes=main,mirror,prepass vertex=none cutout
        //@ pipeline resident_hair passes=main,mirror,prepass vertex=none cutout cull=none
        //@ pipeline resident_wisps passes=main,mirror vertex=none blend=alpha cull=none
        //@ pipeline resident_brow passes=main,mirror vertex=none cutout
        //@ pipeline resident_lash passes=main,mirror vertex=none cutout cull=none
        //@ pipeline resident_eye passes=main,mirror vertex=none
        //@ pipeline resident_mouth passes=main,mirror vertex=none
        //@ pipeline resident_depth passes=sun,lamp vertex=none
        //@ pipeline resident_depth_cutout passes=sun,lamp vertex=none cutout cull=none",
    ),
    (
        "blanket.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline blanket passes=main,mirror,prepass,sun,lamp",
    ),
    (
        "ground.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline ground passes=main,prepass,sun vertex=terrain
        //@ pipeline ground_dig passes=main,prepass,sun vertex=terrain defines=DIG later
        //@ pipeline lawn_ground passes=main,prepass vertex=terrain defines=LAWN",
    ),
    (
        "grass.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline grass passes=main vertex=none cull=none",
    ),
    (
        "wind.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline trunk passes=main,prepass,sun,lamp
        //@ pipeline leaves passes=main,prepass,sun,lamp cutout cull=none
        //@ pipeline plant passes=main,sun cutout cull=none",
    ),
    (
        "impostor.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline impostor passes=main,sun vertex=none cutout cull=none",
    ),
    (
        "water.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline water passes=main vertex=terrain blend=alpha",
    ),
    (
        "sky.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline sky passes=main,mirror vertex=none depth=test cull=none",
    ),
    (
        "town.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline town_building passes=main,sun vertex=none",
    ),
    (
        "overlay.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline contact_shadow passes=main blend=premul
        //@ pipeline light_pool passes=main blend=add
        //@ pipeline highlight passes=main blend=alpha later
        //@ pipeline use_overlay passes=main blend=alpha vertex=none later
        //@ pipeline land_cursor passes=main blend=alpha vertex=none later",
    ),
    (
        "unlit.wgsl",
        "lib/standin.wgsl",
        "
        //@ pipeline ghost passes=main blend=alpha later
        //@ pipeline arrow passes=main later
        //@ pipeline build_fx passes=main blend=add vertex=none later
        //@ pipeline grid passes=main blend=alpha vertex=none later
        //@ pipeline marker passes=main blend=alpha later
        //@ pipeline handle passes=main depth=always later
        //@ pipeline far_depth passes=main vertex=none blend=none depth=far later",
    ),
    (
        "post/post.wgsl",
        "lib/standin_post.wgsl",
        "
        //@ pipeline bloom_down passes=post target=hdr later
        //@ pipeline bloom_up passes=post target=hdr blend=add later
        //@ pipeline fxaa passes=post target=canvas
        //@ pipeline glass_blur passes=post target=ldr later",
    ),
    (
        "post/ao.wgsl",
        "lib/standin_compute.wgsl",
        "
        //@ compute ao entry=main defines=AO",
    ),
];

const PASSES: &[&str] = &["main", "mirror", "prepass", "sun", "lamp", "post"];
const VERTEX: &[&str] = &["static", "house", "terrain", "lines", "none"];
const BLEND: &[&str] = &["opaque", "alpha", "premul", "add", "none"];
const CULL: &[&str] = &["back", "none"];
const DEPTH: &[&str] = &["write", "test", "always", "far"];
const TARGET: &[&str] = &["hdr", "ldr", "canvas"];
const LAYOUT: &[&str] = &["scene", "post", "lines", "compute", "auto"];

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("src/wgsl");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    for f in &files {
        println!("cargo:rerun-if-changed={}", root.join(f).display());
    }
    files.sort();

    let mut table = Table::default();
    for file in &files {
        let text = read(&root, file);
        table.alone.push((file.clone(), assemble(&root, file, &[])));
        table.rows(&root, file, file, &text, false);
    }
    for (file, standin, rows) in PLANNED {
        if !files.iter().any(|f| f == file) {
            table.rows(&root, file, standin, rows, true);
        }
    }

    let mut out = String::new();
    let lit = |s: &str| format!("r####\"{s}\"####");
    out.push_str(
        "/// The assembled modules, deduplicated by source.\npub static MODULES: &[Module] = &[\n",
    );
    for m in &table.modules {
        writeln!(
            out,
            "    Module {{ name: {:?}, file: {:?}, standin: {}, source: {} }},",
            m.name,
            m.file,
            m.standin,
            lit(&m.source)
        )
        .unwrap();
    }
    out.push_str("];\n/// Every file assembled alone, no defines (each must validate so).\npub static FILES: &[(&str, &str)] = &[\n");
    for (f, s) in &table.alone {
        writeln!(out, "    ({f:?}, {}),", lit(s)).unwrap();
    }
    out.push_str("];\n/// The render pipelines: one row a (surface, pass).\npub static RENDER: &[RenderRow] = &[\n");
    out.push_str(&table.render);
    out.push_str("];\n/// The compute pipelines.\npub static COMPUTE: &[ComputeRow] = &[\n");
    out.push_str(&table.compute);
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("pipelines.rs");
    fs::write(dest, out).unwrap();
}

struct Mod {
    name: String,
    file: String,
    standin: bool,
    source: String,
}

#[derive(Default)]
struct Table {
    modules: Vec<Mod>,
    alone: Vec<(String, String)>,
    render: String,
    compute: String,
    names: HashSet<String>,
}

impl Table {
    /// The module of `src` with `defines` (an index; equal sources share one).
    fn module(
        &mut self,
        root: &Path,
        file: &str,
        src: &str,
        defines: &[String],
        standin: Option<usize>,
    ) -> usize {
        let mut defines = defines.to_vec();
        if standin.is_some() {
            defines.push("STANDIN".into());
        }
        let mut source = assemble(root, src, &defines);
        if let Some(salt) = standin {
            // A stand-in is its own compile, as the file it stands for will be.
            writeln!(source, "const STANDIN_SALT: f32 = {salt}.0;").unwrap();
        }
        if let Some(i) = self.modules.iter().position(|m| m.source == source) {
            return i;
        }
        self.modules.push(Mod {
            name: format!("{file} [{}]", defines.join(" ")),
            file: file.into(),
            standin: standin.is_some(),
            source,
        });
        self.modules.len() - 1
    }

    fn rows(&mut self, root: &Path, file: &str, src: &str, text: &str, standin: bool) {
        for (n, line) in text.lines().enumerate() {
            let Some(rest) = line.trim().strip_prefix("//@") else {
                continue;
            };
            let at = format!("{file}:{}", n + 1);
            let mut words = rest.split_whitespace();
            let kind = words.next().unwrap_or("");
            let name = words
                .next()
                .unwrap_or_else(|| panic!("{at}: a row needs a name"));
            assert!(
                self.names.insert(name.into()),
                "{at}: {name} is named twice"
            );
            let mut keys = BTreeMap::new();
            for w in words {
                let (k, v) = w.split_once('=').unwrap_or((w, ""));
                keys.insert(k, v);
            }
            let mut take = |k: &str, allowed: &[&str], default: &str| -> String {
                let v = keys.remove(k).unwrap_or(default);
                assert!(
                    allowed.is_empty() || allowed.contains(&v),
                    "{at}: {k}={v} is not one of {allowed:?}"
                );
                v.to_string()
            };
            let mut defines: Vec<String> = take("defines", &[], "")
                .split(',')
                .filter(|d| !d.is_empty())
                .map(String::from)
                .collect();
            let salt = standin.then_some(self.modules.len());
            match kind {
                "compute" => {
                    let entry = take("entry", &[], "main");
                    let layout = take("layout", LAYOUT, "compute");
                    defines.push("PASS_COMPUTE".into());
                    let module = self.module(root, file, src, &defines, salt);
                    writeln!(
                        self.compute,
                        "    ComputeRow {{ name: {name:?}, module: {module}, entry: {entry:?}, layout: Layout::{} }},",
                        camel(&layout)
                    )
                    .unwrap();
                }
                "pipeline" => {
                    let passes = take("passes", &[], "");
                    let vertex = take("vertex", VERTEX, "static");
                    let blend = take("blend", BLEND, "opaque");
                    let cull = take("cull", CULL, "back");
                    let depth = take(
                        "depth",
                        DEPTH,
                        if blend == "opaque" { "write" } else { "test" },
                    );
                    let target = take("target", TARGET, "hdr");
                    let post = passes == "post";
                    let layout = take(
                        "layout",
                        LAYOUT,
                        if post {
                            "post"
                        } else if vertex == "lines" {
                            "lines"
                        } else {
                            "scene"
                        },
                    );
                    let bias = take("bias", &[], "0,0");
                    let (constant, slope) = bias
                        .split_once(',')
                        .and_then(|(c, s)| Some((c.parse::<i32>().ok()?, s.parse::<f32>().ok()?)))
                        .unwrap_or_else(|| panic!("{at}: bias={bias} is not <constant>,<slope>"));
                    let [cutout, lines, later, dev] =
                        ["cutout", "lines", "later", "dev"].map(|f| keys.remove(f).is_some());
                    assert!(keys.is_empty(), "{at}: unknown keys {:?}", keys.keys());
                    if cutout {
                        defines.push("CUTOUT".into());
                    }
                    for pass in passes.split(',') {
                        assert!(
                            PASSES.contains(&pass),
                            "{at}: pass {pass:?} is not one of {PASSES:?}"
                        );
                        // Shadows ignore the wall-cut stream (the whole house casts); depth passes declare only the
                        // position unless they test alpha.
                        let mut vertex = vertex.clone();
                        if matches!(pass, "sun" | "lamp") && vertex == "house" {
                            vertex = "static".into();
                        }
                        if matches!(pass, "prepass" | "sun" | "lamp")
                            && !cutout
                            && matches!(&*vertex, "static" | "house" | "terrain")
                        {
                            vertex += "_position";
                        }
                        let vertex = vertex.as_str();
                        let kind = match pass {
                            "main" | "mirror" => "PASS_COLOR",
                            "prepass" => "PASS_PREPASS",
                            "sun" | "lamp" => "PASS_SHADOW",
                            _ => "PASS_POST",
                        };
                        let mut d = defines.clone();
                        d.push(kind.into());
                        d.push(format!("VERTEX_{}", vertex.to_uppercase()));
                        let module = self.module(root, file, src, &d, salt);
                        writeln!(
                            self.render,
                            "    RenderRow {{ name: {name:?}, pass: Pass::{}, module: {module}, vertex: Vertex::{}, \
                             blend: Blend::{}, cull: Cull::{}, depth: Depth::{}, target: Target::{}, layout: Layout::{}, \
                             bias: ({constant}, {slope:?}), cutout: {cutout}, lines: {lines}, later: {later}, dev: {dev} }},",
                            camel(pass), camel(vertex), camel(&blend), camel(&cull), camel(&depth), camel(&target),
                            camel(&layout)
                        )
                        .unwrap();
                    }
                }
                _ => panic!("{at}: `//@ {kind}`: a row is `//@ pipeline` or `//@ compute`"),
            }
        }
    }
}

/// `static_position` → `StaticPosition`.
fn camel(s: &str) -> String {
    s.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out);
        } else if p.extension().is_some_and(|x| x == "wgsl") {
            out.push(
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn read(root: &Path, file: &str) -> String {
    fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("wgsl/{file}: {e}"))
}

/// `file` with its includes and `#if`s resolved under `defines`.
fn assemble(root: &Path, file: &str, defines: &[String]) -> String {
    let mut out = String::new();
    include(root, file, defines, &mut HashSet::new(), &mut out);
    out
}

fn include(
    root: &Path,
    file: &str,
    defines: &[String],
    seen: &mut HashSet<String>,
    out: &mut String,
) {
    if !seen.insert(file.into()) {
        return;
    }
    // (enclosing branch active, a branch of this `#if` was taken, this branch active)
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    let active = |s: &Vec<(bool, bool, bool)>| s.last().is_none_or(|t| t.2);
    for (n, line) in read(root, file).lines().enumerate() {
        let at = || format!("wgsl/{file}:{}", n + 1);
        let t = line.trim_start();
        if t.starts_with("//@") {
            continue;
        }
        let Some(directive) = t.strip_prefix('#') else {
            if active(&stack) {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        };
        let (word, arg) = directive.split_once(' ').unwrap_or((directive, ""));
        match word.trim() {
            "if" => {
                let outer = active(&stack);
                let on = outer && eval(arg, defines);
                stack.push((outer, on, on));
            }
            "elif" => {
                let (outer, taken, _) = stack
                    .pop()
                    .unwrap_or_else(|| panic!("{}: #elif without #if", at()));
                let on = outer && !taken && eval(arg, defines);
                stack.push((outer, taken || on, on));
            }
            "else" => {
                let (outer, taken, _) = stack
                    .pop()
                    .unwrap_or_else(|| panic!("{}: #else without #if", at()));
                stack.push((outer, true, outer && !taken));
            }
            "endif" => {
                stack
                    .pop()
                    .unwrap_or_else(|| panic!("{}: #endif without #if", at()));
            }
            "include" => {
                if active(&stack) {
                    let path = arg.trim().trim_matches('"');
                    assert!(root.join(path).is_file(), "{}: no wgsl/{path}", at());
                    include(root, path, defines, seen, out);
                }
            }
            other => panic!("{}: unknown directive #{other}", at()),
        }
    }
    assert!(stack.is_empty(), "wgsl/{file}: #if without #endif");
}

/// `A || B && !C`: `&&` binds tighter; a name is on when it is defined.
fn eval(expr: &str, defines: &[String]) -> bool {
    expr.split("||").any(|all| {
        all.split("&&").all(|term| {
            let term = term.trim();
            match term.strip_prefix('!') {
                Some(name) => !defines.iter().any(|d| d == name.trim()),
                None => defines.iter().any(|d| d == term),
            }
        })
    })
}
