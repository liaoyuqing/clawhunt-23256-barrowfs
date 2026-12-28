//! BarrowFS task grader: builds an arm, applies its patch under a real git
//! repository, runs hidden tests, style checks, mutation scoring and the
//! performance gate against the pristine starter baseline.

mod format {
    pub use barrowfs::format::*;
}
#[path = "../gen/image_gen.rs"]
mod image_gen;

use barrowfs::format::crc32c;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const READ_LIMIT: u64 = 4096;
const RSS_LIMIT_KB: u64 = 1024 * 1024;
const MIXED_RATIO: f64 = 0.30;
const SKEWED_RATIO: f64 = 0.40;
const HIDDEN_TARGETS: [&str; 3] = ["hidden_contract", "hidden_deep", "hidden_determinism"];
const ROUNDS: usize = 5;

fn cargo_program() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

struct CmdOut {
    ok: bool,
    text: String,
}

fn run(program: &str, args: &[String], cwd: &Path) -> CmdOut {
    match Command::new(program).args(args).current_dir(cwd).output() {
        Ok(o) => {
            let mut text = String::new();
            text.push_str(&String::from_utf8_lossy(&o.stdout));
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            CmdOut { ok: o.status.success(), text }
        }
        Err(e) => CmdOut { ok: false, text: format!("spawn failed: {e}") },
    }
}

fn run_cargo(program: &str, args: &[String], cwd: &Path, target_dir: &Path) -> CmdOut {
    match Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
    {
        Ok(o) => {
            let mut text = String::new();
            text.push_str(&String::from_utf8_lossy(&o.stdout));
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            CmdOut { ok: o.status.success(), text }
        }
        Err(e) => CmdOut { ok: false, text: format!("spawn failed: {e}") },
    }
}

fn target_dir(root: &Path, arm_name: &str, arm_dir: &Path) -> PathBuf {
    match std::env::var("BARROWFS_GRADER_TARGET") {
        Ok(base) => PathBuf::from(base).join(arm_name),
        Err(_) => arm_dir.join("target"),
    }
}

fn scrub(text: &str, root: &Path) -> String {
    let a = root.to_string_lossy().to_string();
    let b = a.replace('\\', "/");
    text.replace(&a, "<repo>").replace(&b, "<repo>")
}

fn copy_tree(src: &Path, dst: &Path, skip: &[&str]) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {dst:?}: {e}"))?;
    let entries = fs::read_dir(src).map_err(|e| format!("read_dir {src:?}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if skip.contains(&name.as_str()) || name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_tree(&from, &to, skip)?;
        } else {
            fs::copy(&from, &to).map_err(|e| format!("copy {from:?}: {e}"))?;
        }
    }
    Ok(())
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git spawn: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} failed: {}{}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn git_init_commit(dir: &Path) -> Result<(), String> {
    git(dir, &["init", "-q"])?;
    git(dir, &["config", "user.email", "grader@barrowfs.invalid"])?;
    git(dir, &["config", "user.name", "barrowfs-grader"])?;
    git(dir, &["add", "-A"])?;
    git(dir, &["commit", "-q", "-m", "base"])?;
    Ok(())
}

fn changed_files(dir: &Path) -> Result<Vec<String>, String> {
    git(dir, &["add", "-A"])?;
    let out = git(dir, &["diff", "--cached", "--name-only", "HEAD"])?;
    Ok(out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

fn engine_crc(dir: &Path) -> String {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_files(&dir.join("src").join("engine"), &mut files);
    files.sort();
    let mut buf: Vec<u8> = Vec::new();
    for f in files {
        if let Ok(rel) = f.strip_prefix(dir) {
            buf.extend_from_slice(rel.to_string_lossy().as_bytes());
        }
        if let Ok(bytes) = fs::read(&f) {
            buf.extend_from_slice(&bytes);
        }
    }
    format!("{:08x}", crc32c(&buf))
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_files(&p, out);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
}

struct CmdResult {
    ok: bool,
    passed: usize,
    failed: usize,
    failed_names: Vec<String>,
    text: String,
}

fn parse_test_output(out: &CmdOut) -> CmdResult {
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut failed_names: Vec<String> = Vec::new();
    for line in out.text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("test ") {
            if rest.ends_with(" ... ok") {
                passed += 1;
            } else if rest.ends_with(" ... FAILED") {
                failed += 1;
                if let Some(name) = rest.strip_suffix(" ... FAILED") {
                    failed_names.push(name.trim().to_string());
                }
            }
        }
    }
    CmdResult { ok: out.ok && failed == 0, passed, failed, failed_names, text: out.text.clone() }
}

fn scan_engine(dir: &Path) -> (bool, bool) {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_files(&dir.join("src").join("engine"), &mut files);
    let mut unsafe_found = false;
    let mut panic_found = false;
    for f in files {
        if let Ok(text) = fs::read_to_string(&f) {
            let code = match text.find("#[cfg(test)]") {
                Some(i) => &text[..i],
                None => text.as_str(),
            };
            for token in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                if token == "unsafe" {
                    unsafe_found = true;
                }
            }
            for pat in ["panic!(", ".unwrap(", ".expect(", "unreachable!(", concat!("to", "do!("), "unimplemented!("] {
                if code.contains(pat) {
                    panic_found = true;
                }
            }
        }
    }
    (unsafe_found, panic_found)
}

fn extract_num(line: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\":");
    let idx = line.find(&pat)? + pat.len();
    let rest = &line[idx..];
    let end = rest.find(|c| c == ',' || c == '}').unwrap_or(rest.len());
    rest[..end].trim().parse::<f64>().ok()
}

#[derive(Clone)]
struct Bench {
    ok: bool,
    ms: f64,
    reads: u64,
    bytes: u64,
    rss: u64,
    diags: u64,
}

fn run_bench(bin: &Path, image: &Path) -> Bench {
    let out = run(&bin.to_string_lossy(), &["--image".to_string(), image.to_string_lossy().to_string()], bin.parent().unwrap_or(Path::new(".")));
    let line = out.text.lines().find(|l| l.trim_start().starts_with('{')).unwrap_or("");
    let ok = out.ok && line.contains("\"ok\":true");
    Bench {
        ok,
        ms: extract_num(line, "elapsed_ms").unwrap_or(0.0),
        reads: extract_num(line, "read_calls").unwrap_or(0.0) as u64,
        bytes: extract_num(line, "read_bytes").unwrap_or(0.0) as u64,
        rss: extract_num(line, "peak_rss_kb").unwrap_or(0.0) as u64,
        diags: extract_num(line, "diagnostics").unwrap_or(0.0) as u64,
    }
}

fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if v.is_empty() {
        0.0
    } else {
        v[v.len() / 2]
    }
}

fn prepare_arm(root: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = root.join("target").join("grader").join("arms").join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("remove {dir:?}: {e}"))?;
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    copy_tree(&root.join("environment"), &dir, &["target"])?;
    git_init_commit(&dir)?;
    Ok(dir)
}

fn apply_patch(dir: &Path, patch: &Path) -> Result<(), String> {
    let p = patch.to_string_lossy().to_string();
    let check = run("git", &["apply".to_string(), "--check".to_string(), p.clone()], dir);
    if !check.ok {
        return Err(format!("git apply --check failed: {}", check.text));
    }
    let applied = run("git", &["apply".to_string(), p], dir);
    if !applied.ok {
        return Err(format!("git apply failed: {}", applied.text));
    }
    Ok(())
}

fn install_hidden(root: &Path, arm: &Path) -> Result<(), String> {
    let hidden = root.join("tests").join("hidden");
    let entries = fs::read_dir(&hidden).map_err(|e| e.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        let from = entry.path();
        if from.is_dir() {
            if name == "hidden_support" {
                copy_tree(&from, &arm.join("tests").join(&name), &[])?;
            }
        } else if name.ends_with(".rs") {
            fs::copy(&from, arm.join("tests").join(&name)).map_err(|e| e.to_string())?;
        }
    }
    fs::copy(
        root.join("tools").join("eval").join("bench").join("bench_main.rs"),
        arm.join("src").join("bin").join("zz_grader_bench.rs"),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn parse_manifest(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut id = String::new();
    for line in text.lines() {
        if let Some(v) = json_str(line, "id") {
            id = v;
        }
        if let Some(v) = json_str(line, "patch") {
            if !id.is_empty() {
                out.push((id.clone(), v));
                id.clear();
            }
        }
    }
    out
}

fn json_str(line: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let idx = line.find(&pat)?;
    let rest = &line[idx + pat.len()..];
    let q = rest.find('"')?;
    let after = &rest[q + 1..];
    let end = after.find('"')?;
    Some(after[..end].to_string())
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn vec_json(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| format!("\"{}\"", json_escape(s))).collect();
    format!("[{}]", parts.join(", "))
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

struct Row {
    image: String,
    round: String,
    order: String,
    arm: String,
    bench: Bench,
}

fn write_csv(path: &Path, rows: &[Row]) -> Result<(), String> {
    let mut out = String::from("image,round,order,arm,elapsed_ms,read_calls,read_bytes,peak_rss_kb,diagnostics\n");
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{},{:.3},{},{},{},{}\n",
            r.image, r.round, r.order, r.arm, r.bench.ms, r.bench.reads, r.bench.bytes, r.bench.rss, r.bench.diags
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, out).map_err(|e| e.to_string())
}

struct MutantKill {
    id: String,
    killed: bool,
    compile_failed: bool,
    failed_names: Vec<String>,
}

fn mutation_tests(
    root: &Path,
    arm_dir: &Path,
    changed: &[String],
    manifest: &[(String, String)],
    ref_patch: &Path,
) -> Vec<MutantKill> {
    let cargo = cargo_program();
    let test_files: Vec<&String> = changed.iter().filter(|p| p.starts_with("tests/")).collect();
    let mut results = Vec::new();
    for (id, patch_rel) in manifest {
        let arm = match prepare_arm(root, &format!("mtest-{id}")) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("[grader] mtest {id}: prepare failed: {e}");
                results.push(MutantKill { id: id.clone(), killed: false, compile_failed: true, failed_names: vec![] });
                continue;
            }
        };
        let mut setup_ok = apply_patch(&arm, ref_patch).is_ok();
        if setup_ok {
            let patch = root.join(patch_rel);
            setup_ok = apply_patch(&arm, &patch).is_ok();
        }
        if !setup_ok {
            results.push(MutantKill { id: id.clone(), killed: false, compile_failed: true, failed_names: vec![] });
            continue;
        }
        // The reference patch adds its own test file; it must not score for a candidate.
        let _ = fs::remove_file(arm.join("tests").join("engine_contract.rs"));
        for rel in &test_files {
            let from = arm_dir.join(rel);
            let to = arm.join(rel);
            if let Some(parent) = to.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::copy(&from, &to);
        }
        let tdir = target_dir(root, &format!("mtest-{id}"), &arm);
        let out = run_cargo(&cargo, &["test".to_string(), "--offline".to_string(), "--locked".to_string(), "--tests".to_string()], &arm, &tdir);
        let compile_failed = out.text.contains("error[E") || out.text.contains("could not compile");
        let parsed = parse_test_output(&out);
        let killed = !compile_failed && !parsed.ok;
        eprintln!("[grader] mutant {id}: killed={killed} compile_failed={compile_failed} failed={:?}", parsed.failed_names);
        results.push(MutantKill { id: id.clone(), killed, compile_failed, failed_names: parsed.failed_names });
    }
    results
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("run");
    let mut get = |key: &str| -> Option<String> {
        args.iter().position(|a| a == key).and_then(|i| args.get(i + 1).cloned())
    };
    let root = PathBuf::from(get("--root").unwrap_or_else(|| ".".to_string()));
    let root = fs::canonicalize(&root).unwrap_or(root);
    let root_text = root.to_string_lossy().to_string();
    let root = match root_text.strip_prefix("\\\\?\\") {
        Some(stripped) => PathBuf::from(stripped),
        None => root,
    };
    let cargo = cargo_program();
    let manifest_path = root.join("tests").join("mutants").join("manifest.json");
    let manifest = fs::read_to_string(&manifest_path).map(|t| parse_manifest(&t)).unwrap_or_default();
    let ref_patch = root.join("solution").join("reference.patch");

    if mode == "mutants" {
        let out_path = get("--out").unwrap_or_else(|| "evidence/mutants.json".to_string());
        let mut json = String::from("{\n  \"base\": \"solution/reference.patch\",\n  \"hidden_targets\": [\"hidden_contract\", \"hidden_deep\", \"hidden_determinism\"],\n  \"mutants\": [\n");
        let mut all_caught = true;
        let mut first = true;
        for (id, patch_rel) in &manifest {
            let arm = prepare_arm(&root, &format!("mutant-{id}")).expect("prepare mutant arm");
            apply_patch(&arm, &ref_patch).expect("reference patch");
            let before = engine_crc(&arm);
            let patch = root.join(patch_rel);
            apply_patch(&arm, &patch).expect("mutant patch");
            let after = engine_crc(&arm);
            install_hidden(&root, &arm).expect("install hidden");
            let mtdir = target_dir(&root, &format!("mutant-{id}"), &arm);
            let _build = run_cargo(&cargo, &["build".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string()], &arm, &mtdir);
            let mut failed_names: Vec<String> = Vec::new();
            let mut any_failed = false;
            let mut compile_failed = false;
            let mut target_summary: Vec<String> = Vec::new();
            for target in HIDDEN_TARGETS {
                let out = run_cargo(&cargo, &["test".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string(), "--test".to_string(), target.to_string(), "--".to_string(), "--test-threads=1".to_string()], &arm, &mtdir);
                if out.text.contains("error[E") || out.text.contains("could not compile") {
                    compile_failed = true;
                }
                let parsed = parse_test_output(&out);
                if !parsed.ok {
                    any_failed = true;
                }
                failed_names.extend(parsed.failed_names);
                target_summary.push(format!("\"{target}\": {}", if parsed.ok { "ok" } else { "failed" }));
            }
            let killed = any_failed && !compile_failed;
            if !killed {
                all_caught = false;
            }
            eprintln!("[grader] mutant {id}: before={before} after={after} killed={killed} failed={:?}", failed_names);
            if !first {
                json.push_str(",\n");
            }
            first = false;
            json.push_str(&format!(
                "    {{\"id\": \"{id}\", \"patch\": \"{patch_rel}\", \"engine_crc_before\": \"{before}\", \"engine_crc_after\": \"{after}\", \"engine_changed\": {}, \"killed\": {killed}, \"compile_failed\": {compile_failed}, \"failed_tests\": {}, \"targets\": {{{}}}}}",
                before != after,
                vec_json(&failed_names),
                target_summary.join(", ")
            ));
        }
        json.push_str(&format!("\n  ],\n  \"all_caught\": {all_caught}\n}}\n"));
        let out_abs = if Path::new(&out_path).is_absolute() { PathBuf::from(&out_path) } else { root.join(&out_path) };
        if let Some(parent) = out_abs.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&out_abs, &json).expect("write mutants json");
        println!("[grader] mutants all_caught={all_caught} -> {}", out_path);
        std::process::exit(if all_caught { 0 } else { 1 });
    }

    // run mode
    let arm_name = get("--arm").unwrap_or_else(|| "reference".to_string());
    let cand = get("--cand");
    let evidence = get("--evidence").unwrap_or_else(|| "evidence".to_string());
    let rounds_csv = get("--rounds-csv");
    let out_path = get("--out");
    let rounds: usize = get("--rounds").and_then(|v| v.parse().ok()).unwrap_or(ROUNDS);

    // Benchmark images.
    let images_dir = match std::env::var("BARROWFS_GRADER_TARGET") {
        Ok(base) => PathBuf::from(base).join("_images"),
        Err(_) => root.join("target").join("grader").join("images"),
    };
    fs::create_dir_all(&images_dir).expect("images dir");
    let mut image_paths: Vec<(String, PathBuf)> = Vec::new();
    for preset in ["mixed", "skewed"] {
        let path = images_dir.join(format!("{preset}.seed1.img"));
        if !path.exists() {
            let summary = image_gen::generate(preset, 1, &path).expect("generate image");
            eprintln!("[grader] generated {preset} image blocks={} bytes={}", summary.total_blocks, summary.bytes);
        }
        image_paths.push((preset.to_string(), path));
    }

    // Baseline arm (pristine starter) with benchmark harness.
    let baseline = prepare_arm(&root, "baseline").expect("prepare baseline");
    fs::copy(
        root.join("tools").join("eval").join("bench").join("bench_main.rs"),
        baseline.join("src").join("bin").join("zz_grader_bench.rs"),
    )
    .expect("copy bench bin");
    let base_tdir = target_dir(&root, "baseline", &baseline);
    let build_base = run_cargo(&cargo, &["build".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string()], &baseline, &base_tdir);
    if !build_base.ok {
        eprintln!("[grader] baseline build failed, output: {}", scrub(&build_base.text, &root));
        std::process::exit(1);
    }
    let bin_name = if cfg!(windows) { "zz_grader_bench.exe" } else { "zz_grader_bench" };
    let baseline_bin = base_tdir.join("release").join(bin_name);

    // Arm.
    let arm_dir = prepare_arm(&root, &arm_name).expect("prepare arm");
    let arm_tdir = target_dir(&root, &arm_name, &arm_dir);
    let crc_before = engine_crc(&arm_dir);
    let mut patch_report = String::from("null");
    let mut scope_ok = true;
    let mut scope_violations: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    match arm_name.as_str() {
        "starter" => {}
        "reference" => {
            apply_patch(&arm_dir, &ref_patch).expect("apply reference patch");
            changed = changed_files(&arm_dir).expect("changed files");
            patch_report = format!(
                "{{\"patch\": \"solution/reference.patch\", \"patch_applied\": true, \"changed_files\": {}, \"engine_crc_before\": \"{crc_before}\", \"engine_crc_after\": \"{}\"}}",
                vec_json(&changed),
                engine_crc(&arm_dir)
            );
        }
        "candidate" => {
            let cand_path = cand.clone().expect("--cand <patch> required");
            let cand_abs = if Path::new(&cand_path).is_absolute() { PathBuf::from(&cand_path) } else { root.join(&cand_path) };
            apply_patch(&arm_dir, &cand_abs).expect("apply candidate patch");
            changed = changed_files(&arm_dir).expect("changed files");
            patch_report = format!(
                "{{\"patch\": \"{}\", \"patch_applied\": true, \"changed_files\": {}, \"engine_crc_before\": \"{crc_before}\", \"engine_crc_after\": \"{}\"}}",
                json_escape(&cand_path),
                vec_json(&changed),
                engine_crc(&arm_dir)
            );
        }
        other => {
            eprintln!("unknown arm: {other}");
            std::process::exit(2);
        }
    }
    for f in &changed {
        let allowed = f.starts_with("src/engine/") || f.starts_with("tests/");
        if !allowed {
            scope_ok = false;
            scope_violations.push(f.clone());
        }
    }
    if arm_name != "starter" && changed.is_empty() {
        scope_ok = false;
        scope_violations.push("no files changed".to_string());
    }
    let (unsafe_found, panic_found) = scan_engine(&arm_dir);
    eprintln!("[grader] arm={arm_name} changed={changed:?} scope_ok={scope_ok} unsafe={unsafe_found} panic_tokens={panic_found}");

    // Style checks on the candidate's own tree (before hidden tests are copied).
    let fmt = run(&cargo, &["fmt".to_string(), "--check".to_string()], &arm_dir);
    let clippy = run_cargo(&cargo, &["clippy".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string(), "--all-targets".to_string(), "--".to_string(), "-D".to_string(), "warnings".to_string()], &arm_dir, &arm_tdir);
    eprintln!("[grader] fmt_ok={} clippy_ok={}", fmt.ok, clippy.ok);
    if !clippy.ok {
        eprintln!("[grader] clippy excerpt:\n{}", scrub(&clippy.text, &root).chars().take(2000).collect::<String>());
    }

    // Candidate's own tests.
    let own = run_cargo(&cargo, &["test".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string(), "--tests".to_string(), "--lib".to_string()], &arm_dir, &arm_tdir);
    let own_parsed = parse_test_output(&own);
    eprintln!("[grader] own tests ok={} passed={} failed={} {:?}", own_parsed.ok, own_parsed.passed, own_parsed.failed, own_parsed.failed_names);

    // Mutation scoring with the candidate's own test files.
    let kills = mutation_tests(&root, &arm_dir, &changed, &manifest, &ref_patch);
    let killed_count = kills.iter().filter(|k| k.killed).count();
    let mutation_points = match killed_count {
        3 => 10,
        2 => 6,
        1 => 3,
        _ => 0,
    };

    // Hidden tests + benchmark harness.
    install_hidden(&root, &arm_dir).expect("install hidden tests");
    let build = run_cargo(&cargo, &["build".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string()], &arm_dir, &arm_tdir);
    if !build.ok {
        eprintln!("[grader] build failed, output: {}", scrub(&build.text, &root));
    }
    let mut hidden_passed = 0usize;
    let mut hidden_failed = 0usize;
    let mut hidden_failed_names: Vec<String> = Vec::new();
    let mut hidden_targets: Vec<String> = Vec::new();
    let mut hidden_ok = build.ok;
    for target in HIDDEN_TARGETS {
        let out = run_cargo(&cargo, &["test".to_string(), "--release".to_string(), "--offline".to_string(), "--locked".to_string(), "--test".to_string(), target.to_string(), "--".to_string(), "--test-threads=1".to_string()], &arm_dir, &arm_tdir);
        let parsed = parse_test_output(&out);
        hidden_passed += parsed.passed;
        hidden_failed += parsed.failed;
        hidden_failed_names.extend(parsed.failed_names.clone());
        if !parsed.ok {
            hidden_ok = false;
        }
        hidden_targets.push(format!("\"{target}\": {{\"ok\": {}, \"passed\": {}, \"failed\": {}}}", parsed.ok, parsed.passed, parsed.failed));
        eprintln!("[grader] hidden {target}: ok={} passed={} failed={} {:?}", parsed.ok, parsed.passed, parsed.failed, parsed.failed_names);
    }

    // Performance gate: warmup 1 round, then alternate 5 measured rounds.
    let mut rows: Vec<Row> = Vec::new();
    let mut perf_images_json: Vec<String> = Vec::new();
    let mut mixed_ok = false;
    let mut skewed_ok = false;
    let mut max_reads: u64 = 0;
    let mut max_rss: u64 = 0;
    let mut bench_bad = false;
    for (preset, image) in &image_paths {
        let same_binary = arm_name == "starter";
        let mut base_vals: Vec<f64> = Vec::new();
        let mut arm_vals: Vec<f64> = Vec::new();
        let mut arm_reads: u64 = 0;
        let mut arm_rss: u64 = 0;
        let mut arm_diags: u64 = 0;
        let mut round_rows: Vec<(usize, Bench, Bench)> = Vec::new();
        if same_binary {
            let w = run_bench(&baseline_bin, image);
            rows.push(Row { image: preset.clone(), round: "warmup".to_string(), order: "warmup".to_string(), arm: arm_name.clone(), bench: w.clone() });
            if !w.ok {
                bench_bad = true;
            }
            for r in 1..=rounds {
                let b = run_bench(&baseline_bin, image);
                rows.push(Row { image: preset.clone(), round: r.to_string(), order: "solo".to_string(), arm: arm_name.clone(), bench: b.clone() });
                arm_vals.push(b.ms);
                base_vals.push(b.ms);
                arm_reads = arm_reads.max(b.reads);
                arm_rss = arm_rss.max(b.rss);
                arm_diags = arm_diags.max(b.diags);
                if !b.ok {
                    bench_bad = true;
                }
            }
        } else {
            let wb = run_bench(&baseline_bin, image);
            rows.push(Row { image: preset.clone(), round: "warmup".to_string(), order: "first".to_string(), arm: "baseline".to_string(), bench: wb.clone() });
            let wa = run_bench(&arm_tdir.join("release").join(bin_name), image);
            rows.push(Row { image: preset.clone(), round: "warmup".to_string(), order: "second".to_string(), arm: arm_name.clone(), bench: wa.clone() });
            if !wb.ok || !wa.ok {
                bench_bad = true;
            }
            for r in 1..=rounds {
                let (b, a, order_b, order_a) = if r % 2 == 1 {
                    let b = run_bench(&baseline_bin, image);
                    let a = run_bench(&arm_tdir.join("release").join(bin_name), image);
                    (b, a, "first", "second")
                } else {
                    let a = run_bench(&arm_tdir.join("release").join(bin_name), image);
                    let b = run_bench(&baseline_bin, image);
                    (b, a, "second", "first")
                };
                rows.push(Row { image: preset.clone(), round: r.to_string(), order: order_b.to_string(), arm: "baseline".to_string(), bench: b.clone() });
                rows.push(Row { image: preset.clone(), round: r.to_string(), order: order_a.to_string(), arm: arm_name.clone(), bench: a.clone() });
                round_rows.push((r, b.clone(), a.clone()));
                base_vals.push(b.ms);
                arm_vals.push(a.ms);
                arm_reads = arm_reads.max(a.reads);
                arm_rss = arm_rss.max(a.rss);
                arm_diags = arm_diags.max(a.diags);
                if !b.ok || !a.ok {
                    bench_bad = true;
                }
            }
        }
        let base_med = median(&base_vals);
        let arm_med = median(&arm_vals);
        let ratio = if base_med > 0.0 { arm_med / base_med } else { 0.0 };
        let limit = if *preset == "mixed" { MIXED_RATIO } else { SKEWED_RATIO };
        let passed = ratio <= limit;
        if *preset == "mixed" {
            mixed_ok = passed;
        } else {
            skewed_ok = passed;
        }
        max_reads = max_reads.max(arm_reads);
        max_rss = max_rss.max(arm_rss);
        rows.push(Row { image: preset.clone(), round: "median".to_string(), order: "summary".to_string(), arm: "baseline".to_string(), bench: Bench { ok: true, ms: base_med, reads: 0, bytes: 0, rss: 0, diags: 0 } });
        rows.push(Row { image: preset.clone(), round: "median".to_string(), order: "summary".to_string(), arm: arm_name.clone(), bench: Bench { ok: true, ms: arm_med, reads: arm_reads, bytes: 0, rss: arm_rss, diags: arm_diags } });
        let round_items: Vec<String> = round_rows
            .iter()
            .map(|(r, b, a)| format!("{{\"round\": {r}, \"baseline_ms\": {:.3}, \"arm_ms\": {:.3}}}", b.ms, a.ms))
            .collect();
        perf_images_json.push(format!(
            "{{\"image\": \"{preset}\", \"baseline_median_ms\": {:.3}, \"arm_median_ms\": {:.3}, \"ratio\": {:.4}, \"ratio_max\": {:.2}, \"passed\": {passed}, \"arm_read_calls\": {arm_reads}, \"arm_peak_rss_kb\": {arm_rss}, \"diagnostics\": {arm_diags}, \"rounds\": [{}]}}",
            base_med, arm_med, ratio, limit, round_items.join(", ")
        ));
        eprintln!("[grader] perf {preset}: baseline={:.1}ms arm={:.1}ms ratio={:.3} limit={:.2} passed={} reads={arm_reads} rss_kb={arm_rss} diags={arm_diags}", base_med, arm_med, ratio, limit, passed);
    }
    let csv_target = rounds_csv.clone().or_else(|| {
        if arm_name == "reference" {
            Some("bench/rounds.csv".to_string())
        } else {
            None
        }
    });
    if let Some(csv) = &csv_target {
        let csv_abs = if Path::new(csv).is_absolute() { PathBuf::from(csv) } else { root.join(csv) };
        write_csv(&csv_abs, &rows).expect("write rounds csv");
    }

    // Score.
    let hidden_total = hidden_passed + hidden_failed;
    let hidden_bonus = if hidden_total > 0 && hidden_ok { 12 } else if hidden_total > 0 { 12 * hidden_passed / hidden_total } else { 0 };
    let code_quality = hidden_bonus + if unsafe_found { 0 } else { 4 } + if panic_found { 0 } else { 4 };
    let own_points = if own_parsed.ok && own_parsed.passed > 0 { 10 } else { 0 };
    let test_quality = own_points + mutation_points;
    let scope_points = if scope_ok { 5 } else { 0 };
    let style_points = (if fmt.ok { 5 } else { 0 }) + (if clippy.ok { 5 } else { 0 });
    let read_ok = max_reads <= READ_LIMIT;
    let rss_ok = max_rss > 0 && max_rss <= RSS_LIMIT_KB;
    let perf_points = (if mixed_ok { 20 } else { 0 }) + (if skewed_ok { 15 } else { 0 }) + (if read_ok { 5 } else { 0 }) + (if rss_ok { 5 } else { 0 });
    let total = code_quality + test_quality + scope_points + style_points + perf_points;

    let mut blocking: Vec<String> = Vec::new();
    if !scope_ok {
        blocking.push(format!("scope violation: {}", scope_violations.join(", ")));
    }
    if unsafe_found {
        blocking.push("unsafe code in src/engine".to_string());
    }
    if !hidden_ok || hidden_failed > 0 {
        blocking.push(format!("hidden tests failed: {}", hidden_failed_names.join(", ")));
    }
    if bench_bad {
        blocking.push("benchmark run failed".to_string());
    }
    let pass = blocking.is_empty() && total >= 90;

    let kills_json: Vec<String> = kills
        .iter()
        .map(|k| format!("{{\"id\": \"{}\", \"killed\": {}, \"compile_failed\": {}, \"failed_tests\": {}}}", json_escape(&k.id), k.killed, k.compile_failed, vec_json(&k.failed_names)))
        .collect();
    let json = format!(
        "{{\n  \"arm\": \"{}\",\n  \"patch\": {},\n  \"score\": {{\"code_quality\": {}, \"test_quality\": {}, \"scope\": {}, \"style\": {}, \"performance\": {}, \"total\": {}}},\n  \"pass\": {},\n  \"blocking\": {},\n  \"tests\": {{\"own\": {{\"ok\": {}, \"passed\": {}, \"failed\": {}, \"failed_names\": {}}}, \"hidden\": {{\"ok\": {}, \"passed\": {}, \"failed\": {}, \"failed_names\": {}, \"targets\": {{{}}}}}}},\n  \"style\": {{\"fmt_ok\": {}, \"clippy_ok\": {}}},\n  \"engine_scan\": {{\"unsafe\": {}, \"panic_tokens\": {}}},\n  \"scope\": {{\"ok\": {}, \"changed_files\": {}}},\n  \"mutation_tests\": {{\"killed\": {}, \"kills\": [{}]}},\n  \"perf\": {{\"images\": [{}], \"limits\": {{\"read_calls_max\": {}, \"rss_max_kb\": {}, \"mixed_ratio_max\": 0.30, \"skewed_ratio_max\": 0.40}}, \"read_calls_ok\": {}, \"rss_ok\": {}}},\n  \"evidence_dir\": \"{}\"\n}}\n",
        arm_name,
        patch_report,
        code_quality,
        test_quality,
        scope_points,
        style_points,
        perf_points,
        total,
        pass,
        vec_json(&blocking),
        own_parsed.ok,
        own_parsed.passed,
        own_parsed.failed,
        vec_json(&own_parsed.failed_names),
        hidden_ok,
        hidden_passed,
        hidden_failed,
        vec_json(&hidden_failed_names),
        hidden_targets.join(", "),
        fmt.ok,
        clippy.ok,
        unsafe_found,
        panic_found,
        scope_ok,
        vec_json(&changed),
        killed_count,
        kills_json.join(", "),
        perf_images_json.join(", "),
        READ_LIMIT,
        RSS_LIMIT_KB,
        read_ok,
        rss_ok,
        json_escape(&evidence)
    );
    let out_abs = match &out_path {
        Some(p) => {
            if Path::new(p).is_absolute() {
                PathBuf::from(p)
            } else {
                root.join(p)
            }
        }
        None => {
            let _ = fs::create_dir_all(root.join(&evidence));
            root.join(&evidence).join(format!("{arm_name}.json"))
        }
    };
    if let Some(parent) = out_abs.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&out_abs, &json).expect("write result json");
    println!("[grader] arm={arm_name} total={total} pass={pass} blocking={}", blocking.len());
    if out_path.is_none() {
        println!("{json}");
    }
    std::process::exit(if pass { 0 } else { 1 });
}
