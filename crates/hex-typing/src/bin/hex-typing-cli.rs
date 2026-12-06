//! Fast zero-dependency batch JSONL evaluation oracle for `crates/hex-typing`.
//!
//! Reads JSONL records `{id, typed, next_word_probes?, points?}` on `stdin` and writes
//! `{id, decoded, next_word_top3, latency_ms}` JSONL predictions on `stdout`.

use hex_typing::decoder::{
    BeamScratch, DecoderPolicy, HxnmInterpolator, KeyLayout, LanguageModel, PolicyMode, Sidecars,
    TapPoint, decode_sentence, predict_next_words_for_prefix,
};
use hex_typing::hextm::Hextm;
use hex_typing::hxkg::Hxkg;
use hex_typing::hxnm::Hxnm;
use hex_typing::mmap::ReadOnlyMmap;
use std::io::{self, BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

// ============================================================================
// Minimal RFC 8259 JSON parser & writer (zero external crate dependencies)
// ============================================================================

#[derive(Debug, Clone)]
enum JsonVal {
    Null,
    Bool,
    Num,
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn as_obj(&self) -> Option<&[(String, JsonVal)]> {
        match self {
            Self::Obj(entries) => Some(entries),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Arr(items) => Some(items),
            _ => None,
        }
    }
}

fn obj_get<'a>(entries: &'a [(String, JsonVal)], key: &str) -> Option<&'a JsonVal> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            b: src.as_bytes(),
            i: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn parse_value(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        let Some(&ch) = self.b.get(self.i) else {
            return Err(String::from("unexpected EOF"));
        };
        match ch {
            b'"' => self.parse_string().map(JsonVal::Str),
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b't' => {
                if self.b.get(self.i..self.i + 4) == Some(b"true") {
                    self.i += 4;
                    Ok(JsonVal::Bool)
                } else {
                    Err(String::from("invalid literal"))
                }
            }
            b'f' => {
                if self.b.get(self.i..self.i + 5) == Some(b"false") {
                    self.i += 5;
                    Ok(JsonVal::Bool)
                } else {
                    Err(String::from("invalid literal"))
                }
            }
            b'n' => {
                if self.b.get(self.i..self.i + 4) == Some(b"null") {
                    self.i += 4;
                    Ok(JsonVal::Null)
                } else {
                    Err(String::from("invalid literal"))
                }
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("unexpected byte 0x{ch:02x} at {}", self.i)),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let Some(slice) = self.b.get(self.i..self.i + 4) else {
            return Err(String::from("truncated \\u escape"));
        };
        let mut val = 0u16;
        for &c in slice {
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => return Err(String::from("invalid hex in \\u escape")),
            };
            val = (val << 4) | u16::from(d);
        }
        self.i += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err(String::from("expected '\"'"));
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let b0 = self.b[self.i];
            if b0 == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if b0 == b'\\' {
                self.i += 1;
                let Some(&esc) = self.b.get(self.i) else {
                    return Err(String::from("truncated escape"));
                };
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let u1 = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&u1) {
                            if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                return Err(String::from("unpaired high surrogate"));
                            }
                            self.i += 2;
                            let u2 = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&u2) {
                                return Err(String::from("invalid low surrogate"));
                            }
                            let scalar =
                                0x10000 + ((u32::from(u1 - 0xD800)) << 10) + u32::from(u2 - 0xDC00);
                            let ch = char::from_u32(scalar)
                                .ok_or_else(|| String::from("invalid scalar"))?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(u32::from(u1))
                                .ok_or_else(|| String::from("unpaired low surrogate"))?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(String::from("unknown escape")),
                }
            } else {
                let rest = core::str::from_utf8(&self.b[self.i..])
                    .map_err(|_| String::from("invalid UTF-8 in JSON string"))?;
                let ch = rest.chars().next().unwrap();
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err(String::from("unterminated JSON string"))
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(
                self.b[self.i],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.i += 1;
        }
        let s = core::str::from_utf8(&self.b[start..self.i])
            .map_err(|_| String::from("invalid number"))?;
        let _v = s
            .parse::<f64>()
            .map_err(|_| format!("invalid number {s:?}"))?;
        Ok(JsonVal::Num)
    }

    fn parse_array(&mut self) -> Result<JsonVal, String> {
        self.i += 1; // '['
        self.skip_ws();
        let mut out = Vec::new();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(JsonVal::Arr(out));
        }
        loop {
            out.push(self.parse_value()?);
            self.skip_ws();
            match self.b.get(self.i) {
                Some(&b',') => {
                    self.i += 1;
                }
                Some(&b']') => {
                    self.i += 1;
                    return Ok(JsonVal::Arr(out));
                }
                _ => return Err(String::from("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonVal, String> {
        self.i += 1; // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(JsonVal::Obj(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.b.get(self.i) != Some(&b':') {
                return Err(String::from("expected ':' after object key"));
            }
            self.i += 1;
            let val = self.parse_value()?;
            entries.push((key, val));
            self.skip_ws();
            match self.b.get(self.i) {
                Some(&b',') => {
                    self.i += 1;
                }
                Some(&b'}') => {
                    self.i += 1;
                    return Ok(JsonVal::Obj(entries));
                }
                _ => return Err(String::from("expected ',' or '}' in object")),
            }
        }
    }
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let code = c as u32;
                let hex = b"0123456789abcdef";
                out.push_str("\\u00");
                out.push(hex[((code >> 4) & 0xF) as usize] as char);
                out.push(hex[(code & 0xF) as usize] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn parse_points_field(points_raw: &str, typed: &str) -> Option<Vec<TapPoint>> {
    let mut pts = Vec::new();
    for tok in points_raw.split_whitespace() {
        let (xs, ys) = tok.split_once(',')?;
        let x = xs.parse::<f32>().ok()?;
        let y = ys.parse::<f32>().ok()?;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        pts.push(TapPoint::new(x, y));
    }
    let want = typed.chars().count();
    if pts.len() == want {
        Some(pts)
    } else if pts.len() == want + 1 && !typed.ends_with(' ') {
        pts.truncate(want);
        Some(pts)
    } else {
        None
    }
}

struct CliArgs {
    arm: Option<String>,
    model_path: Option<PathBuf>,
    hxkg_path: Option<PathBuf>,
    hxnm_path: Option<PathBuf>,
    valid_path: Option<PathBuf>,
    lambda: Option<f32>,
    policy: Option<PolicyMode>,
}

fn parse_cli_args() -> Result<CliArgs, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut out = CliArgs {
        arm: None,
        model_path: None,
        hxkg_path: None,
        hxnm_path: None,
        valid_path: None,
        lambda: None,
        policy: None,
    };

    let mut i = 0usize;
    while i < raw.len() {
        match raw[i].as_str() {
            "eval" | "--batch" => {
                i += 1;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: hex-typing-cli [eval] [--model <path.hextm>] [--hxkg <path.hxkg>] [--hxnm <path.hxnm>] [--lambda <0..1>] [--policy <legacy|h1>] [--valid <path.valid>] [--batch]"
                );
                std::process::exit(0);
            }
            "--arm" => {
                let val = raw.get(i + 1).ok_or("--arm requires a value")?;
                out.arm = Some(val.clone());
                i += 2;
            }
            "--model" => {
                let val = raw.get(i + 1).ok_or("--model requires a path")?;
                out.model_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--hxkg" => {
                let val = raw.get(i + 1).ok_or("--hxkg requires a path")?;
                out.hxkg_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--hxnm" => {
                let val = raw.get(i + 1).ok_or("--hxnm requires a path")?;
                out.hxnm_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--valid" => {
                let val = raw.get(i + 1).ok_or("--valid requires a path")?;
                out.valid_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--lambda" => {
                let val = raw.get(i + 1).ok_or("--lambda requires a float in 0..=1")?;
                let parsed = val
                    .parse::<f32>()
                    .map_err(|_| format!("invalid --lambda {val:?}"))?;
                if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                    return Err(format!("--lambda must be within 0.0..=1.0, got {val}"));
                }
                out.lambda = Some(parsed);
                i += 2;
            }
            "--policy" => {
                let val = raw.get(i + 1).ok_or("--policy requires legacy or h1")?;
                out.policy = match val.as_str() {
                    "legacy" => Some(PolicyMode::Legacy),
                    "h1" => Some(PolicyMode::H1),
                    _ => return Err(format!("unsupported --policy {val:?} (expected legacy|h1)")),
                };
                i += 2;
            }
            other => return Err(format!("unknown CLI flag {other:?}")),
        }
    }
    Ok(out)
}

fn lookup_startup_env(key: &str) -> Option<String> {
    std::env::vars()
        .find(|(k, v)| k == key && !v.is_empty())
        .map(|(_, v)| v)
}

fn resolve_model_path(args: &CliArgs) -> Result<PathBuf, String> {
    if let Some(p) = &args.model_path {
        return Ok(p.clone());
    }
    for env_key in [
        "HEX_TYPING_V4_MODEL",
        "HEX_TYPING_MODEL",
        "HEX_TYPING_V3_MODEL",
    ] {
        if let Some(val) = lookup_startup_env(env_key) {
            let p = PathBuf::from(val);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut dir_opt: Option<&Path> = Some(cwd.as_path());
    for _ in 0..4 {
        let Some(base) = dir_opt else {
            break;
        };
        for rel in [
            "ios/HEXKeyboard/TypingModel/en.hextm",
            "android/app/src/main/assets/typing/en.hextm",
        ] {
            let cand = base.join(rel);
            if cand.is_file() {
                return Ok(cand);
            }
        }
        dir_opt = base.parent();
    }
    Err(String::from(
        "no .hextm model found; pass --model <path.hextm>",
    ))
}

fn run() -> Result<(), String> {
    let args = parse_cli_args()?;
    let model_path = resolve_model_path(&args)?;
    let model_mmap = ReadOnlyMmap::open(&model_path)
        .map_err(|e| format!("failed to mmap {}: {e}", model_path.display()))?;
    let hextm = Hextm::open(&model_mmap)
        .map_err(|e| format!("invalid .hextm header in {}: {e:?}", model_path.display()))?;

    let hxkg_mmap = match &args.hxkg_path {
        Some(p) => Some(
            ReadOnlyMmap::open(p).map_err(|e| format!("failed to mmap {}: {e}", p.display()))?,
        ),
        None => None,
    };
    let hxkg = match &hxkg_mmap {
        Some(m) => Some(Hxkg::open(m).map_err(|e| format!("invalid .hxkg header: {e:?}"))?),
        None => None,
    };

    let hxnm_effective_path = args.hxnm_path.clone().or_else(|| {
        if args.arm.as_deref() == Some("v4+hxnm") {
            lookup_startup_env("HEX_TYPING_HXNM_MODEL").map(PathBuf::from)
        } else {
            None
        }
    });
    let hxnm_mmap = match &hxnm_effective_path {
        Some(p) => Some(
            ReadOnlyMmap::open(p).map_err(|e| format!("failed to mmap {}: {e}", p.display()))?,
        ),
        None => None,
    };
    let hxnm_model = match &hxnm_mmap {
        Some(m) => Some(Hxnm::open(m).map_err(|e| format!("invalid .hxnm header: {e:?}"))?),
        None => None,
    };
    let lambda = args
        .lambda
        .unwrap_or(if hxnm_model.is_some() { 0.35 } else { 0.0 });
    let hxnm_interp = hxnm_model
        .as_ref()
        .map(|m| HxnmInterpolator::new(m, lambda));

    let mode = args.policy.unwrap_or(match args.arm.as_deref() {
        Some("legacy" | "v3-legacy") => PolicyMode::Legacy,
        _ => PolicyMode::H1,
    });
    let lang = hextm.language();
    let policy = match mode {
        PolicyMode::Legacy => DecoderPolicy::legacy().tuned_for_language(lang),
        PolicyMode::H1 => DecoderPolicy::h1().tuned_for_language(lang),
    };
    let layout = KeyLayout::for_language(lang);
    let sidecars = Sidecars::discover_for_model(&hextm, &model_path, args.valid_path.as_deref());
    let mut scratch = BeamScratch::new();

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    let mut line_buf = String::with_capacity(1024);
    let mut out_line = String::with_capacity(1024);

    let mut reader = stdin.lock();
    loop {
        line_buf.clear();
        let n_read = reader
            .read_line(&mut line_buf)
            .map_err(|e| format!("stdin read error: {e}"))?;
        if n_read == 0 {
            break;
        }
        let trimmed = line_buf.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut parser = JsonParser::new(trimmed);
        let root = parser.parse_value()?;
        let entries = root
            .as_obj()
            .ok_or_else(|| String::from("JSONL row must be a JSON object"))?;
        let id = obj_get(entries, "id")
            .and_then(JsonVal::as_str)
            .ok_or_else(|| String::from("missing string field 'id'"))?;
        let typed = obj_get(entries, "typed")
            .and_then(JsonVal::as_str)
            .ok_or_else(|| format!("missing string field 'typed' on {id}"))?;
        let points = obj_get(entries, "points")
            .and_then(JsonVal::as_str)
            .and_then(|s| parse_points_field(s, typed));

        let t0 = Instant::now();
        let decoded = decode_sentence(
            &hextm,
            &layout,
            hxkg.as_ref(),
            hxnm_interp.as_ref(),
            &policy,
            &sidecars,
            &mut scratch,
            typed,
            points.as_deref(),
        );

        let mut nw_results: Vec<(String, Vec<String>)> = Vec::new();
        if let Some(probes_arr) = obj_get(entries, "next_word_probes").and_then(JsonVal::as_arr) {
            nw_results.reserve(probes_arr.len());
            for probe_val in probes_arr {
                if let Some(p_obj) = probe_val.as_obj()
                    && let Some(prefix) = obj_get(p_obj, "prefix").and_then(JsonVal::as_str)
                {
                    let top3 = predict_next_words_for_prefix(
                        &hextm,
                        hxnm_interp.as_ref(),
                        &policy,
                        &sidecars,
                        prefix,
                        3,
                    );
                    nw_results.push((String::from(prefix), top3));
                }
            }
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

        out_line.clear();
        out_line.push_str("{\"id\":");
        write_json_str(&mut out_line, id);
        out_line.push_str(",\"decoded\":");
        write_json_str(&mut out_line, &decoded);
        out_line.push_str(",\"next_word_top3\":{");
        for (idx, (prefix, cands)) in nw_results.iter().enumerate() {
            if idx > 0 {
                out_line.push(',');
            }
            write_json_str(&mut out_line, prefix);
            out_line.push_str(":[");
            for (j, w) in cands.iter().enumerate() {
                if j > 0 {
                    out_line.push(',');
                }
                write_json_str(&mut out_line, w);
            }
            out_line.push(']');
        }
        out_line.push_str(&format!("}},\"latency_ms\":{elapsed_ms:.4}}}\n"));
        writer
            .write_all(out_line.as_bytes())
            .map_err(|e| format!("stdout write error: {e}"))?;
    }
    writer
        .flush()
        .map_err(|e| format!("stdout flush error: {e}"))?;
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("hex-typing-cli error: {err}");
        std::process::exit(1);
    }
}
