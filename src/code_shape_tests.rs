use std::collections::HashMap;
use std::fs;
use std::path::Path;

const FILE_FAIL: usize = 1500;
const SIZE_EXC: &str = "scripts/file-size-exceptions.txt";

const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "vendor",
    "vendored",
    "third_party",
    "target",
    "dist",
    "build",
    ".build",
    "out",
    "generated",
    "__generated__",
    "gen",
    "fixture",
    "fixtures",
    "Pods",
    "DerivedData",
];

const TEST_DIRS: &[&str] = &["test", "tests", "benches", "e2e", "__tests__"];

fn is_source_ext(path: &str) -> bool {
    path.ends_with(".rs")
        || path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".swift")
}

fn is_skipped(path: &str) -> bool {
    if path.ends_with(".d.ts") || path.ends_with("_generated.rs") {
        return true;
    }
    for infix in [".generated.", ".gen.", ".g.", ".pb."] {
        for ext in ["rs", "ts", "tsx", "swift"] {
            if path.ends_with(&format!("{infix}{ext}")) {
                return true;
            }
        }
    }
    path.split('/')
        .rev()
        .skip(1)
        .any(|seg| SKIPPED_DIRS.contains(&seg))
}

fn is_source(path: &str) -> bool {
    is_source_ext(path) && !is_skipped(path)
}

fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    if matches!(name, "test.rs" | "tests.rs")
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
        || name.ends_with(".test.ts")
        || name.ends_with(".test.tsx")
        || name.ends_with(".spec.ts")
        || name.ends_with(".spec.tsx")
        || name.ends_with("Tests.swift")
    {
        return true;
    }
    path.split('/')
        .rev()
        .skip(1)
        .any(|seg| TEST_DIRS.contains(&seg) || seg.ends_with("Tests"))
}

fn braces(line: &str) -> isize {
    let mut no_escapes = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let _ = chars.next();
        } else {
            no_escapes.push(c);
        }
    }

    let mut no_strings = String::with_capacity(no_escapes.len());
    let mut rest = no_escapes.as_str();
    while let Some(open) = rest.find('"') {
        no_strings.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('"') {
            rest = &after[close + 1..];
        } else {
            no_strings.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    no_strings.push_str(rest);

    let chars: Vec<char> = no_strings.chars().collect();
    let mut no_chars = String::with_capacity(no_strings.len());
    let mut i = 0;
    while i < chars.len() {
        if i + 2 < chars.len() && chars[i] == '\'' && chars[i + 2] == '\'' {
            i += 3;
        } else {
            no_chars.push(chars[i]);
            i += 1;
        }
    }

    let cleaned = match no_chars.find("//") {
        Some(idx) => &no_chars[..idx],
        None => no_chars.as_str(),
    };
    let opens = cleaned.bytes().filter(|&b| b == b'{').count() as isize;
    let closes = cleaned.bytes().filter(|&b| b == b'}').count() as isize;
    opens - closes
}

fn measure_code_lines(path: &str, text: &str) -> usize {
    if is_test(path) {
        return 0;
    }
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    if !path.ends_with(".rs") {
        return lines.len();
    }

    let mut code = 0;
    let mut state = 0_u8;
    let mut depth = 0_isize;
    for line in lines {
        let trimmed = line.trim_start();
        if state == 0 {
            if trimmed.starts_with("#[cfg(test)]") {
                state = 1;
            } else {
                code += 1;
            }
            continue;
        }
        if state == 1 {
            if trimmed.starts_with("#[") {
                continue;
            }
            let d = braces(line);
            if d > 0 || line.contains('{') {
                depth = d;
                state = if depth > 0 { 2 } else { 0 };
            } else if line.trim_end().ends_with(';') {
                state = 0;
            }
            continue;
        }
        depth += braces(line);
        if depth <= 0 {
            state = 0;
        }
    }
    code
}

fn parse_exceptions(text: &str) -> HashMap<String, Option<usize>> {
    let mut out = HashMap::new();
    for raw in text.split('\n') {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(raw_path) = parts.next() else {
            continue;
        };
        let path = raw_path.trim_end_matches('/').to_owned();
        let ceiling = parts
            .next()
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<usize>().ok());
        out.insert(path, ceiling);
    }
    out
}

fn check_hard_violations(
    files: &[String],
    code_lines: &HashMap<String, usize>,
    size_exc_text: &str,
) -> Vec<String> {
    let sources: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|p| is_source(p))
        .collect();
    let size_exc = parse_exceptions(size_exc_text);

    let allowed = |key: &str, count: usize| -> bool {
        match size_exc.get(key) {
            None => false,
            Some(None) => true,
            Some(Some(ceiling)) => count <= *ceiling,
        }
    };

    let mut failures = Vec::new();
    for &path in &sources {
        let Some(&lines) = code_lines.get(path) else {
            continue;
        };
        if lines > FILE_FAIL && !allowed(path, lines) {
            let limit = size_exc.get(path).and_then(|c| *c).unwrap_or(FILE_FAIL);
            failures.push(format!(
                "file over limit: {path} has {lines} non-test lines (limit {limit})"
            ));
        }
    }

    failures
}

#[test]
fn repo_satisfies_code_shape() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if !root.join(".git").exists() {
        return;
    }
    let Ok(output) = crate::desktop::background_process::command("git")
        .args(["-C", env!("CARGO_MANIFEST_DIR"), "ls-files", "-z"])
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let files: Vec<String> = raw
        .split('\0')
        .filter(|p| {
            !p.is_empty() && !p.starts_with("node_modules/") && !p.contains("/node_modules/")
        })
        .map(str::to_owned)
        .collect();

    let mut code_lines = HashMap::new();
    for path in &files {
        if is_source(path)
            && let Ok(bytes) = fs::read(root.join(path))
        {
            let text = String::from_utf8_lossy(&bytes);
            code_lines.insert(path.clone(), measure_code_lines(path, &text));
        }
    }

    let size_exc = fs::read_to_string(root.join(SIZE_EXC)).unwrap_or_default();
    let failures = check_hard_violations(&files, &code_lines, &size_exc);
    assert!(
        failures.is_empty(),
        "code-shape check failed (run `python3 scripts/code-shape.py --check`):\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn inline_cfg_test_items_are_excluded_from_code_lines() {
    let src = "\
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod external_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds() {
        assert_eq!(add(1, 2), 3);
    }
}
";
    assert_eq!(measure_code_lines("src/math.rs", src), 5);
    assert_eq!(measure_code_lines("src/math_tests.rs", src), 0);
}

#[test]
fn size_ceilings_are_enforced() {
    let files = vec!["src/big.rs".to_owned()];
    let mut lines = HashMap::new();
    lines.insert("src/big.rs".to_owned(), 1600);

    let failures = check_hard_violations(&files, &lines, "");
    assert_eq!(failures.len(), 1, "{failures:?}");

    let allowed = check_hard_violations(&files, &lines, "src/big.rs 1600\n");
    assert!(allowed.is_empty(), "{allowed:?}");

    let exceeded = check_hard_violations(&files, &lines, "src/big.rs 1599\n");
    assert_eq!(exceeded.len(), 1, "{exceeded:?}");
}

#[test]
fn nix_fileset_includes_compile_time_embedded_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Ok(nix_pkg) = fs::read_to_string(root.join("nix/package.nix")) else {
        return;
    };
    let Ok(output) = crate::desktop::background_process::command("git")
        .args([
            "-C",
            env!("CARGO_MANIFEST_DIR"),
            "ls-files",
            "-z",
            "src",
            "crates",
        ])
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    const WHOLE_DIRS: &[&str] = &[
        "src/",
        "crates/",
        "tests/",
        "native/",
        "resources/",
        "assets/",
        "packaging/",
        "skills/",
    ];
    let mut missing = Vec::new();
    for rel in String::from_utf8_lossy(&output.stdout).split('\0') {
        if !rel.ends_with(".rs")
            || rel.ends_with("/macos.rs")
            || rel.contains("/macos/")
            || rel.starts_with("src/macos")
            || rel.ends_with("/windows.rs")
            || rel.contains("/windows/")
            || rel.starts_with("src/windows")
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(root.join(rel)) else {
            continue;
        };
        let parent = root.join(rel).parent().unwrap_or(root).to_path_buf();
        for macro_prefix in ["include_str!(\"", "include_bytes!(\""] {
            let mut rest = text.as_str();
            while let Some(idx) = rest.find(macro_prefix) {
                rest = &rest[idx + macro_prefix.len()..];
                let Some(end) = rest.find('"') else {
                    break;
                };
                let arg = &rest[..end];
                rest = &rest[end + 1..];
                let Ok(canon) = parent.join(arg).canonicalize() else {
                    continue;
                };
                let Ok(root_canon) = root.canonicalize() else {
                    continue;
                };
                let Ok(repo_rel) = canon.strip_prefix(&root_canon) else {
                    continue;
                };
                let repo_rel = repo_rel.to_string_lossy().replace('\\', "/");
                if WHOLE_DIRS.iter().any(|dir| repo_rel.starts_with(dir)) {
                    continue;
                }
                let expected = format!("../{repo_rel}");
                if !nix_pkg.contains(&expected) {
                    missing.push(format!(
                        "{rel} embeds {repo_rel} (missing `{expected}` in nix/package.nix)"
                    ));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "Nix sandbox fileset is missing embedded files:\n  {}",
        missing.join("\n  ")
    );
}
