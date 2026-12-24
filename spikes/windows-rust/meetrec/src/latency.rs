//! Latency probe of dictation (plan windows-latency, S1): where the time
//! between the key release and the Ctrl+V goes, in one text file per session,
//! `%USERPROFILE%\.voxis\logs\latencia-<YYYYMMDD-HHMMSS>.txt`.
//!
//! The file holds numbers only: no dictated text (only its character count),
//! no audio (only its length), no folder, no microphone name, no overlay token
//! and no text of a whisper log line. Model and VAD go in by file name, the
//! GPU name only through `clean`. Only `note_log`, `observe_device` and
//! `file_name_only` take text.
//!
//! Plain `std`, no parent module: the S1 gate compiles this file alone on
//! Linux with `rustc --test`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Job lines kept per session; later jobs only add the limit line.
pub const MAX_JOBS: usize = 200;
/// Meta A and meta B: release to paste at most this, in ms (G1 item 3).
const META_MS: i64 = 700;
const META_A_MIN: usize = 20;
const META_B_MIN: usize = 3;
const PAUSE_S: u64 = 60;
const LONG_AUDIO_MS: u64 = 9_000;
const ENGINE_P90_MAX: i64 = 600;
const STAGE_P90_MAX: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Ptt,
    Hf,
}

/// How a job ended: `Ok` is a paste that sent Ctrl+V.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paste {
    Ok,
    Empty,
    ClipboardFailed,
    InjectFailed,
    SkippedElevated,
    EngineFailed,
}

impl Paste {
    fn name(self) -> &'static str {
        match self {
            Paste::Ok => "ok",
            Paste::Empty => "empty",
            Paste::ClipboardFailed => "clipboard_failed",
            Paste::InjectFailed => "inject_failed",
            Paste::SkippedElevated => "skipped_elevated",
            Paste::EngineFailed => "engine_failed",
        }
    }
}

/// The backend whisper.cpp said it used; `Null` when it said nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    Named(String),
    CpuFallback,
    Null,
}

impl Backend {
    fn value(&self) -> String {
        match self {
            Backend::Named(name) => {
                let n = clean(name.clone(), |c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-', 32);
                if n.is_empty() { "null".to_owned() } else { n }
            }
            Backend::CpuFallback => "cpu_fallback".to_owned(),
            Backend::Null => "null".to_owned(),
        }
    }
}

/// The rules of the plan's decision table, in the order `decide` tries them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    R0,
    R1,
    R2,
    R3,
    R4,
    R5,
    R6,
    Incompleto,
}

impl Rule {
    pub fn name(self) -> &'static str {
        match self {
            Rule::R0 => "R0",
            Rule::R1 => "R1",
            Rule::R2 => "R2",
            Rule::R3 => "R3",
            Rule::R4 => "R4",
            Rule::R5 => "R5",
            Rule::R6 => "R6",
            Rule::Incompleto => "incompleto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Meta {
    Sim,
    Nao,
    Incompleto,
}

impl Meta {
    fn name(self) -> &'static str {
        match self {
            Meta::Sim => "sim",
            Meta::Nao => "nao",
            Meta::Incompleto => "incompleto",
        }
    }
}

/// One dictation job, in integer ms; `None` is a stage the job did not reach
/// (or, in hands-free, one it does not have).
#[derive(Debug, Clone)]
pub struct Job {
    pub mode: Mode,
    pub audio_ms: u64,
    pub chars: u64,
    pub idle_s: u64,
    pub hook_ms: Option<u64>,
    pub stop_ms: Option<u64>,
    pub ui_ms: Option<u64>,
    pub rs_ms: Option<u64>,
    pub wait_ms: Option<u64>,
    pub engine_ms: Option<u64>,
    pub text_ms: Option<u64>,
    pub paste_ms: Option<u64>,
    /// unix ms of `released`, as in the dictate log line
    pub released_ms: u64,
    /// unix ms of the Ctrl+V, as `paste_ms` of the dictate log line
    pub injected_ms: Option<u64>,
    pub wlog: u64,
    pub loads: u64,
    pub vad_loads: u64,
    pub paste: Paste,
}

impl Job {
    /// Release to Ctrl+V, only for a job that pasted.
    pub fn total_ms(&self) -> Option<u64> {
        match (self.paste, self.injected_ms) {
            (Paste::Ok, Some(injected)) => Some(injected.saturating_sub(self.released_ms)),
            _ => None,
        }
    }

    /// What the measured stages inside the total leave out, signed. In
    /// hands-free, `released` comes after `to_16k`, so rs is outside the total.
    fn gap_ms(&self) -> Option<i64> {
        let total = self.total_ms()? as i64;
        let inside = match self.mode {
            Mode::Ptt => vec![self.stop_ms, self.ui_ms, self.rs_ms, self.wait_ms, self.engine_ms, self.text_ms, self.paste_ms],
            Mode::Hf => vec![self.wait_ms, self.engine_ms, self.text_ms, self.paste_ms],
        };
        let mut sum = 0i64;
        for stage in inside {
            sum += stage? as i64;
        }
        Some(total - sum)
    }

    fn line(&self, seq: usize) -> String {
        format!(
            "lat seq={seq} mode={} audio_s={}.{} chars={} idle_s={} hook_ms={} stop_ms={} ui_ms={} rs_ms={} wait_ms={} \
engine_ms={} text_ms={} paste_ms={} total_ms={} gap_ms={} wlog={} loads={} vad_loads={} paste={}",
            match self.mode {
                Mode::Ptt => "ptt",
                Mode::Hf => "hf",
            },
            self.audio_ms / 1000,
            self.audio_ms % 1000 / 100,
            self.chars,
            self.idle_s,
            num(self.hook_ms),
            num(self.stop_ms),
            num(self.ui_ms),
            num(self.rs_ms),
            num(self.wait_ms),
            num(self.engine_ms),
            num(self.text_ms),
            num(self.paste_ms),
            num(self.total_ms()),
            num(self.gap_ms()),
            self.wlog,
            self.loads,
            self.vad_loads,
            self.paste.name(),
        )
    }
}

/// The first line of the file, written when dictation is ready.
#[derive(Debug, Clone)]
pub struct Header {
    pub probe: &'static str,
    /// GITHUB_SHA at compile time, or `local`
    pub build: String,
    pub exe_bytes: u64,
    pub cublas: bool,
    pub backend: Backend,
    pub gpu: Option<String>,
    /// model path: only its file name reaches the file
    pub model: String,
    pub model_bytes: u64,
    /// VAD model path: only its file name reaches the file
    pub vad: String,
    pub beam: u64,
    pub lang: String,
    pub load_ms: u64,
    pub warmup_ms: u64,
    pub ready_ms: u64,
    pub gpu_devices: u64,
    pub cpu_devices: u64,
}

impl Header {
    fn line(&self) -> String {
        // a CI commit hash keeps its hex digits; anything else is a local build
        let build = clean(self.build.clone(), |c| c.is_ascii_hexdigit(), 40);
        let build = if self.build == "local" || build.is_empty() { "local".to_owned() } else { build };
        let gpu = match &self.gpu {
            Some(g) => format!("\"{}\"", clean(g.clone(), gpu_char, 64)),
            None => "null".to_owned(),
        };
        format!(
            "voxis-latencia v1 probe={} build={} exe_bytes={} cublas={} backend={} gpu={gpu} model={} model_bytes={} \
vad={} beam={} lang={} load_ms={} warmup_ms={} ready_ms={} devices=gpu:{},cpu:{}",
            self.probe,
            build,
            self.exe_bytes,
            if self.cublas { "present" } else { "absent" },
            self.backend.value(),
            clean(file_name_only(&self.model), name_char, 64),
            self.model_bytes,
            clean(file_name_only(&self.vad), name_char, 64),
            self.beam,
            clean(self.lang.clone(), |c| c.is_ascii_alphabetic(), 8),
            self.load_ms,
            self.warmup_ms,
            self.ready_ms,
            self.gpu_devices,
            self.cpu_devices,
        )
    }
}

/// One dictation session: the header, up to `MAX_JOBS` job lines, and
/// whether more jobs came.
pub struct Session {
    header: Option<Header>,
    jobs: Vec<Job>,
    over_limit: bool,
}

impl Session {
    pub const fn new() -> Session {
        Session { header: None, jobs: Vec::new(), over_limit: false }
    }

    pub fn set_header(&mut self, header: Header) {
        self.header = Some(header);
    }

    pub fn push(&mut self, job: Job) {
        if self.jobs.len() < MAX_JOBS {
            self.jobs.push(job);
        } else {
            self.over_limit = true;
        }
    }

    /// The whole file: header, job lines, the limit line, the summary.
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(h) = &self.header {
            out.push_str(&h.line());
            out.push('\n');
        }
        for (i, job) in self.jobs.iter().enumerate() {
            out.push_str(&job.line(i + 1));
            out.push('\n');
        }
        if self.over_limit {
            out.push_str("limite: 200 ditados nesta sessao\n");
        }
        let backend = self.header.as_ref().map(|h| h.backend.clone()).unwrap_or(Backend::Null);
        for line in summary(&backend, &self.jobs) {
            out.push_str(&line);
            out.push('\n');
        }
        out
    }
}

// ---------------------------------------------------------------- summary

#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Primeira,
    Falhas,
    HandsFree,
    Longas,
    AposPausa,
    Seguidos,
}

/// The one summary row of a job, in the plan's order (criterion 5).
fn row(seq: usize, job: &Job) -> Row {
    if seq == 1 {
        Row::Primeira
    } else if job.paste != Paste::Ok {
        Row::Falhas
    } else if job.mode == Mode::Hf {
        Row::HandsFree
    } else if job.audio_ms > LONG_AUDIO_MS {
        Row::Longas
    } else if job.idle_s >= PAUSE_S {
        Row::AposPausa
    } else {
        Row::Seguidos
    }
}

fn in_row(jobs: &[Job], wanted: Row) -> Vec<&Job> {
    jobs.iter().enumerate().filter(|(i, j)| row(i + 1, j) == wanted).map(|(_, j)| j).collect()
}

/// Nearest rank: rank = ceil(p × n / 100), 1-based, values sorted ascending.
pub fn nearest_rank(mut values: Vec<i64>, p: u64) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let n = values.len() as u64;
    let rank = ((p * n + 99) / 100).max(1).min(n);
    Some(values[(rank - 1) as usize])
}

fn pct(jobs: &[&Job], stage: fn(&Job) -> Option<i64>, p: u64) -> Option<i64> {
    nearest_rank(jobs.iter().filter_map(|j| stage(j)).collect(), p)
}

fn total(j: &Job) -> Option<i64> {
    j.total_ms().map(|t| t as i64)
}

fn engine(j: &Job) -> Option<i64> {
    j.engine_ms.map(|v| v as i64)
}

/// The stages rule R5 looks at, by name.
fn stages() -> [(&'static str, fn(&Job) -> Option<i64>); 8] {
    [
        ("hook", |j| j.hook_ms.map(|v| v as i64)),
        ("stop", |j| j.stop_ms.map(|v| v as i64)),
        ("ui", |j| j.ui_ms.map(|v| v as i64)),
        ("rs", |j| j.rs_ms.map(|v| v as i64)),
        ("wait", |j| j.wait_ms.map(|v| v as i64)),
        ("text", |j| j.text_ms.map(|v| v as i64)),
        ("paste", |j| j.paste_ms.map(|v| v as i64)),
        ("gap", |j| j.gap_ms()),
    ]
}

fn meta_a(seg: &[&Job]) -> Meta {
    match pct(seg, total, 90) {
        _ if seg.len() < META_A_MIN => Meta::Incompleto,
        Some(p90) if p90 <= META_MS => Meta::Sim,
        _ => Meta::Nao,
    }
}

fn meta_b(apos: &[&Job]) -> Meta {
    match pct(apos, total, 100) {
        _ if apos.len() < META_B_MIN => Meta::Incompleto,
        Some(max) if max <= META_MS => Meta::Sim,
        _ => Meta::Nao,
    }
}

/// The first rule of the decision table that holds (criterion 7).
pub fn decide(backend: &Backend, jobs: &[Job]) -> Rule {
    let seg = in_row(jobs, Row::Seguidos);
    let apos = in_row(jobs, Row::AposPausa);
    let cuda = matches!(backend, Backend::Named(name) if name.starts_with("CUDA"));
    let (a, b) = (meta_a(&seg), meta_b(&apos));
    let over = |v: Option<i64>, limit: i64| v.is_some_and(|x| x > limit);
    if !cuda {
        return Rule::R1;
    }
    if seg.len() < META_A_MIN || apos.len() < META_B_MIN {
        return Rule::Incompleto;
    }
    if a == Meta::Sim && b == Meta::Sim {
        return Rule::R0;
    }
    if seg.iter().chain(apos.iter()).any(|j| j.loads >= 1) {
        return Rule::R2;
    }
    if a == Meta::Sim {
        if let (Some(after), Some(steady)) = (pct(&apos, engine, 50), pct(&seg, engine, 50)) {
            if 2 * after > 3 * steady {
                return Rule::R3;
            }
        }
    }
    if over(pct(&seg, engine, 90), ENGINE_P90_MAX) {
        return Rule::R4;
    }
    if stages().iter().any(|(_, stage)| over(pct(&seg, *stage, 90), STAGE_P90_MAX)) {
        return Rule::R5;
    }
    Rule::R6
}

fn summary(backend: &Backend, jobs: &[Job]) -> Vec<String> {
    let seg = in_row(jobs, Row::Seguidos);
    let apos = in_row(jobs, Row::AposPausa);
    let first = in_row(jobs, Row::Primeira);
    let long = in_row(jobs, Row::Longas);
    let hf = in_row(jobs, Row::HandsFree);
    let failed = in_row(jobs, Row::Falhas);
    let p = |rows: &[&Job], stage: fn(&Job) -> Option<i64>, q: u64| num(pct(rows, stage, q));
    let st = stages();
    let stage_p90 = |i: usize| p(&seg, st[i].1, 90);
    let count = |what: Paste| failed.iter().filter(|j| j.paste == what).count();
    vec![
        format!(
            "resumo seguidos n={} p50={} p90={} p95={} max={} hook_p90={} stop_p90={} ui_p90={} rs_p90={} wait_p90={} \
engine_p50={} engine_p90={} text_p90={} paste_p90={} gap_p90={}",
            seg.len(),
            p(&seg, total, 50),
            p(&seg, total, 90),
            p(&seg, total, 95),
            p(&seg, total, 100),
            stage_p90(0),
            stage_p90(1),
            stage_p90(2),
            stage_p90(3),
            stage_p90(4),
            p(&seg, engine, 50),
            p(&seg, engine, 90),
            stage_p90(5),
            stage_p90(6),
            stage_p90(7),
        ),
        format!("resumo apos_pausa n={} max={} engine_p50={}", apos.len(), p(&apos, total, 100), p(&apos, engine, 50)),
        format!("resumo primeira n={} total_ms={}", first.len(), num(first.first().and_then(|j| j.total_ms()))),
        format!("resumo longas n={} p50={} max={}", long.len(), p(&long, total, 50), p(&long, total, 100)),
        format!("resumo hands_free n={} p50={} max={}", hf.len(), p(&hf, total, 50), p(&hf, total, 100)),
        format!(
            "resumo falhas n={} empty={} clipboard_failed={} inject_failed={} skipped_elevated={} engine_failed={}",
            failed.len(),
            count(Paste::Empty),
            count(Paste::ClipboardFailed),
            count(Paste::InjectFailed),
            count(Paste::SkippedElevated),
            count(Paste::EngineFailed),
        ),
        format!("meta_a={} meta_b={}", meta_a(&seg).name(), meta_b(&apos).name()),
        format!("decisao={}", decide(backend, jobs).name()),
    ]
}

// ---------------------------------------------------------------- whisper log

static WLOG: AtomicU64 = AtomicU64::new(0);
static LOADS: AtomicU64 = AtomicU64::new(0);
static VAD_LOADS: AtomicU64 = AtomicU64::new(0);
static GPU: Mutex<Option<String>> = Mutex::new(None);

/// The whisper log counters at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counters {
    pub wlog: u64,
    pub loads: u64,
    pub vad_loads: u64,
}

impl Counters {
    /// The change from `start` to this reading.
    pub fn since(&self, start: &Counters) -> Counters {
        Counters {
            wlog: self.wlog.saturating_sub(start.wlog),
            loads: self.loads.saturating_sub(start.loads),
            vad_loads: self.vad_loads.saturating_sub(start.vad_loads),
        }
    }
}

pub fn counters() -> Counters {
    Counters {
        wlog: WLOG.load(Ordering::SeqCst),
        loads: LOADS.load(Ordering::SeqCst),
        vad_loads: VAD_LOADS.load(Ordering::SeqCst),
    }
}

/// The GPU name of the first device line, already cleaned.
pub fn gpu_name() -> Option<String> {
    GPU.lock().ok().and_then(|g| g.clone())
}

/// One whisper or ggml log line: counted, and read for the GPU name. The
/// line itself is never kept.
pub fn note_log(line: &str) {
    WLOG.fetch_add(1, Ordering::SeqCst);
    if line.contains("whisper_model_load: loading model") {
        LOADS.fetch_add(1, Ordering::SeqCst);
    }
    if line.to_lowercase().contains("loading vad model") {
        VAD_LOADS.fetch_add(1, Ordering::SeqCst);
    }
    if let Ok(mut gpu) = GPU.lock() {
        if gpu.is_none() {
            *gpu = observe_device(line);
        }
    }
}

/// The GPU name of `Device <n>: <name>, compute capability` (CUDA) or
/// `ggml_vulkan: <n> = <name> (` (Vulkan), cleaned.
pub fn observe_device(line: &str) -> Option<String> {
    let after_number = |rest: &str, sep: &str| -> Option<String> {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        rest[digits..].strip_prefix(sep).map(str::to_owned)
    };
    let name = if let Some(i) = line.find("Device ") {
        let rest = after_number(&line[i + "Device ".len()..], ": ")?;
        rest[..rest.find(", compute capability")?].to_owned()
    } else if let Some(i) = line.find("ggml_vulkan: ") {
        let rest = after_number(&line[i + "ggml_vulkan: ".len()..], " = ")?;
        rest[..rest.find(" (")?].to_owned()
    } else {
        return None;
    };
    let name = clean(name, gpu_char, 64);
    (!name.trim().is_empty()).then(|| name.trim().to_owned())
}

fn gpu_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '(' | ')' | '-')
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

// ---------------------------------------------------------------- helpers

/// The last part of a Windows or Unix path.
pub fn file_name_only(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned()
}

/// Whole milliseconds, truncated.
pub fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

/// Only the characters `keep` allows, at most `max` of them.
fn clean(text: String, keep: fn(char) -> bool, max: usize) -> String {
    text.chars().filter(|&c| keep(c)).take(max).collect()
}

fn num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "-".to_owned())
}

#[cfg(test)]
mod tests {
    // `super` here is latency.rs itself: the file still compiles alone (the S1 gate runs it alone)
    use super::*;

    const RELEASED: u64 = 1_000_000;

    /// A push-to-talk job that pasted: stop, ui, rs, wait and text 5 ms each, paste 10 ms,
    /// so gap = total - engine - 35.
    fn ptt(idle_s: u64, total: u64, engine: u64) -> Job {
        Job {
            mode: Mode::Ptt,
            audio_ms: 2_000,
            chars: 30,
            idle_s,
            hook_ms: Some(5),
            stop_ms: Some(5),
            ui_ms: Some(5),
            rs_ms: Some(5),
            wait_ms: Some(5),
            engine_ms: Some(engine),
            text_ms: Some(5),
            paste_ms: Some(10),
            released_ms: RELEASED,
            injected_ms: Some(RELEASED + total),
            wlog: 0,
            loads: 0,
            vad_loads: 0,
            paste: Paste::Ok,
        }
    }

    fn header(backend: Backend) -> Header {
        Header {
            probe: "s1",
            build: "local".to_owned(),
            exe_bytes: 1234,
            cublas: true,
            backend,
            gpu: Some("NVIDIA GeForce RTX 4070 Ti".to_owned()),
            model: "C:\\Users\\x\\.voxis\\models\\ggml-large-v3-turbo.bin".to_owned(),
            model_bytes: 99,
            vad: "/home/x/ggml-silero-v5.1.2.bin".to_owned(),
            beam: 5,
            lang: "pt".to_owned(),
            load_ms: 800,
            warmup_ms: 120,
            ready_ms: 2100,
            gpu_devices: 1,
            cpu_devices: 1,
        }
    }

    /// seq 1 (primeira), then `seg` seguidos and `apos` apos_pausa jobs.
    fn scenario(seg: Vec<Job>, apos: Vec<Job>) -> Vec<Job> {
        let mut jobs = vec![ptt(0, 900, 860)];
        jobs.extend(seg);
        jobs.extend(apos);
        jobs
    }

    fn twenty(total: u64, engine: u64) -> Vec<Job> {
        (0..20).map(|_| ptt(2, total, engine)).collect()
    }

    fn three(total: u64, engine: u64) -> Vec<Job> {
        (0..3).map(|_| ptt(70, total, engine)).collect()
    }

    fn cuda() -> Backend {
        Backend::Named("CUDA0".to_owned())
    }

    fn line_with(text: String, prefix: String) -> String {
        text.lines().find(|l| l.starts_with(prefix.as_str())).unwrap_or_default().to_owned()
    }

    const F18: [u64; 20] =
        [520, 389, 503, 382, 340, 396, 412, 472, 432, 367, 433, 447, 407, 300, 368, 399, 393, 441, 532, 354];

    // ---------------------------------------------------------------- criterion 4

    #[test]
    fn file_name_only_drops_both_kinds_of_folder() {
        assert_eq!(file_name_only("X:\\m\\ggml-x.bin"), "ggml-x.bin");
        assert_eq!(file_name_only("/a/b/c.bin"), "c.bin");
        assert_eq!(file_name_only("plain.bin"), "plain.bin");
    }

    #[test]
    fn synthetic_session_has_no_path_and_only_known_field_names() {
        let mut h = header(cuda());
        h.gpu = Some("NVIDIA/GeForce\\RTX".to_owned());
        let mut s = Session::new();
        s.set_header(h);
        s.push(ptt(0, 500, 400));
        let mut hf = ptt(3, 450, 380);
        hf.mode = Mode::Hf;
        hf.hook_ms = None;
        hf.stop_ms = None;
        hf.ui_ms = None;
        s.push(hf);
        let mut empty = ptt(4, 0, 300);
        empty.paste = Paste::Empty;
        empty.paste_ms = None;
        empty.injected_ms = None;
        s.push(empty);
        let text = s.render();
        assert!(!text.contains('\\'), "{text}");
        assert!(!text.contains('/'), "{text}");
        let names = [
            "probe", "build", "exe_bytes", "cublas", "backend", "gpu", "model", "model_bytes", "vad", "beam", "lang",
            "load_ms", "warmup_ms", "ready_ms", "devices", "seq", "mode", "audio_s", "chars", "idle_s", "hook_ms",
            "stop_ms", "ui_ms", "rs_ms", "wait_ms", "engine_ms", "text_ms", "paste_ms", "total_ms", "gap_ms", "wlog",
            "loads", "vad_loads", "paste", "n", "p50", "p90", "p95", "max", "hook_p90", "stop_p90", "ui_p90",
            "rs_p90", "wait_p90", "engine_p50", "engine_p90", "text_p90", "paste_p90", "gap_p90", "empty",
            "clipboard_failed", "inject_failed", "skipped_elevated", "engine_failed", "meta_a", "meta_b", "decisao",
        ];
        let words = ["voxis-latencia", "v1", "lat", "resumo", "seguidos", "apos_pausa", "primeira", "longas", "hands_free", "falhas"];
        let gpu_value = text.find("gpu=\"").map(|i| {
            let rest = &text[i + 5..];
            rest[..rest.find('"').unwrap()].to_owned()
        });
        assert_eq!(gpu_value.as_deref(), Some("NVIDIAGeForceRTX"));
        let flat = text.replace("gpu=\"NVIDIAGeForceRTX\"", "gpu=x");
        assert_eq!(text.lines().filter(|l| l.starts_with("lat ")).count(), 3);
        for token in flat.split_whitespace() {
            match token.split_once('=') {
                Some((name, _)) => assert!(names.contains(&name), "unknown field {name}"),
                None => assert!(words.contains(&token), "unknown word {token}"),
            }
        }
    }

    // ---------------------------------------------------------------- criterion 1

    #[test]
    fn header_line_has_the_fields_of_criterion_1() {
        let mut s = Session::new();
        s.set_header(header(cuda()));
        let first = s.render().lines().next().unwrap().to_owned();
        assert_eq!(
            first,
            "voxis-latencia v1 probe=s1 build=local exe_bytes=1234 cublas=present backend=CUDA0 \
gpu=\"NVIDIA GeForce RTX 4070 Ti\" model=ggml-large-v3-turbo.bin model_bytes=99 vad=ggml-silero-v5.1.2.bin \
beam=5 lang=pt load_ms=800 warmup_ms=120 ready_ms=2100 devices=gpu:1,cpu:1"
        );
    }

    #[test]
    fn header_maps_fallback_null_absent_cublas_and_a_ci_sha() {
        let mut h = header(Backend::CpuFallback);
        h.cublas = false;
        h.gpu = None;
        h.build = "0123abcDEF; rm".to_owned();
        let mut s = Session::new();
        s.set_header(h);
        let first = s.render().lines().next().unwrap().to_owned();
        assert!(first.contains(" build=0123abcDEF "), "{first}");
        assert!(first.contains(" cublas=absent backend=cpu_fallback gpu=null "), "{first}");
        let mut s = Session::new();
        s.set_header(header(Backend::Null));
        assert!(s.render().contains(" backend=null "));
    }

    #[test]
    fn header_filters_model_and_vad_names_like_the_other_fields() {
        let mut h = header(cuda());
        h.model = "X:\\m\\ggml \"x\" beam=9\nlat.bin".to_owned();
        h.vad = format!("/v/{}.bin", "s".repeat(80));
        let mut s = Session::new();
        s.set_header(h);
        let text = s.render();
        let first = text.lines().next().unwrap().to_owned();
        assert!(first.contains(" model=ggmlxbeam9lat.bin model_bytes="), "{first}");
        assert!(first.contains(&format!(" vad={} beam=5 ", "s".repeat(64))), "{first}");
        assert!(!text.contains("beam=9"), "{text}");
    }

    #[test]
    fn after_200_jobs_only_the_limit_line_is_added() {
        let mut s = Session::new();
        s.set_header(header(cuda()));
        for _ in 0..203 {
            s.push(ptt(2, 400, 300));
        }
        let text = s.render();
        assert_eq!(text.lines().filter(|l| l.starts_with("lat ")).count(), 200);
        assert_eq!(text.lines().filter(|l| *l == "limite: 200 ditados nesta sessao").count(), 1);
        assert!(text.contains("lat seq=200 "));
        assert!(!text.contains("lat seq=201 "));
    }

    // ---------------------------------------------------------------- criteria 2 and 3

    #[test]
    fn ptt_line_is_integer_ms_with_total_from_release_to_injected_and_signed_gap() {
        let mut j = ptt(12, 430, 400);
        j.audio_ms = 2_380;
        j.wlog = 3;
        let mut s = Session::new();
        s.push(j);
        let text = s.render();
        // gap = 430 - (5+5+5+5+400+5+10) = -5, never clamped
        assert_eq!(
            line_with(text, "lat ".to_owned()),
            "lat seq=1 mode=ptt audio_s=2.3 chars=30 idle_s=12 hook_ms=5 stop_ms=5 ui_ms=5 rs_ms=5 wait_ms=5 \
engine_ms=400 text_ms=5 paste_ms=10 total_ms=430 gap_ms=-5 wlog=3 loads=0 vad_loads=0 paste=ok"
        );
        let j = ptt(0, 430, 400);
        assert_eq!(j.total_ms(), Some(j.injected_ms.unwrap() - j.released_ms));
    }

    #[test]
    fn hf_line_has_dashes_before_send_and_rs_outside_total() {
        let mut j = ptt(1, 500, 300);
        j.mode = Mode::Hf;
        j.hook_ms = None;
        j.stop_ms = None;
        j.ui_ms = None;
        j.rs_ms = Some(40);
        let mut s = Session::new();
        s.push(j);
        // gap = 500 - (5 + 300 + 5 + 10) = 180
        let l = line_with(s.render(), "lat ".to_owned());
        assert!(l.contains(" mode=hf "), "{l}");
        assert!(l.contains(" hook_ms=- stop_ms=- ui_ms=- rs_ms=40 wait_ms=5 "), "{l}");
        assert!(l.contains(" total_ms=500 gap_ms=180 "), "{l}");
    }

    #[test]
    fn failed_jobs_carry_dashes_in_unreached_stages_total_and_gap() {
        let mut empty = ptt(0, 0, 300);
        empty.paste = Paste::Empty;
        empty.paste_ms = None;
        empty.injected_ms = None;
        let mut engine = ptt(0, 0, 250);
        engine.paste = Paste::EngineFailed;
        engine.text_ms = None;
        engine.paste_ms = None;
        engine.injected_ms = None;
        engine.chars = 0;
        let mut s = Session::new();
        for (p, name) in [
            (Paste::ClipboardFailed, "clipboard_failed"),
            (Paste::InjectFailed, "inject_failed"),
            (Paste::SkippedElevated, "skipped_elevated"),
        ] {
            let mut j = ptt(0, 0, 300);
            j.paste = p;
            j.paste_ms = None;
            j.injected_ms = None;
            s.push(j);
            assert!(s.render().contains(&format!("paste_ms=- total_ms=- gap_ms=- wlog=0 loads=0 vad_loads=0 paste={name}")));
        }
        s.push(empty);
        s.push(engine);
        let text = s.render();
        assert!(text.contains("text_ms=5 paste_ms=- total_ms=- gap_ms=- wlog=0 loads=0 vad_loads=0 paste=empty"), "{text}");
        assert!(text.contains("engine_ms=250 text_ms=- paste_ms=- total_ms=- gap_ms=- wlog=0 loads=0 vad_loads=0 paste=engine_failed"), "{text}");
        // seq 1 (clipboard_failed) is primeira, so falhas holds the other four
        assert!(text.contains("resumo falhas n=4 empty=1 clipboard_failed=0 inject_failed=1 skipped_elevated=1 engine_failed=1"), "{text}");
    }

    // ---------------------------------------------------------------- criterion 5

    #[test]
    fn nearest_rank_percentiles() {
        let v: Vec<i64> = F18.iter().map(|&x| x as i64).collect();
        assert_eq!(nearest_rank(v.clone(), 50), Some(399));
        assert_eq!(nearest_rank(v.clone(), 90), Some(503));
        assert_eq!(nearest_rank(v.clone(), 95), Some(520));
        assert_eq!(nearest_rank(v, 100), Some(532));
        assert_eq!(nearest_rank(vec![7], 90), Some(7));
        assert_eq!(nearest_rank(Vec::new(), 90), None);
    }

    #[test]
    fn f18_totals_as_seguidos_give_the_known_row_and_meta_a() {
        let seg: Vec<Job> = F18.iter().map(|&t| ptt(2, t, t - 40)).collect();
        let mut s = Session::new();
        for j in scenario(seg.clone(), Vec::new()) {
            s.push(j);
        }
        let text = s.render();
        assert!(text.contains("resumo seguidos n=20 p50=399 p90=503 p95=520 max=532 "), "{text}");
        assert!(text.contains("meta_a=sim "), "{text}");
        let mut s = Session::new();
        for j in scenario(seg[..19].to_vec(), Vec::new()) {
            s.push(j);
        }
        assert!(s.render().contains("meta_a=incompleto "));
    }

    #[test]
    fn meta_b_holds_only_with_every_apos_pausa_at_most_700_and_three_cases() {
        let apos = |totals: Vec<u64>| -> String {
            let mut s = Session::new();
            for j in scenario(twenty(400, 300), totals.into_iter().map(|t| ptt(70, t, 300)).collect()) {
                s.push(j);
            }
            line_with(s.render(), "meta_a=".to_owned())
        };
        assert_eq!(apos(vec![650, 700, 690]), "meta_a=sim meta_b=sim");
        assert_eq!(apos(vec![650, 700, 701]), "meta_a=sim meta_b=nao");
        assert_eq!(apos(vec![650, 700]), "meta_a=sim meta_b=incompleto");
    }

    #[test]
    fn each_job_lands_in_exactly_one_row_in_the_criterion_order() {
        let mut first_failed = ptt(0, 0, 300);
        first_failed.paste = Paste::Empty;
        first_failed.injected_ms = None;
        first_failed.paste_ms = None;
        let mut failed_after_pause = ptt(90, 0, 300);
        failed_after_pause.paste = Paste::InjectFailed;
        failed_after_pause.injected_ms = None;
        failed_after_pause.paste_ms = None;
        let mut hf_long_after_pause = ptt(90, 600, 300);
        hf_long_after_pause.mode = Mode::Hf;
        let mut long_after_pause = ptt(90, 1500, 1200);
        long_after_pause.audio_ms = 9_100;
        let mut nine = ptt(2, 450, 300);
        nine.audio_ms = 9_000;
        let jobs = vec![first_failed, failed_after_pause, hf_long_after_pause, long_after_pause, ptt(60, 480, 300), ptt(59, 470, 300), nine];
        let mut s = Session::new();
        for j in jobs {
            s.push(j);
        }
        let text = s.render();
        assert!(text.contains("resumo primeira n=1 total_ms=-"), "{text}");
        assert!(text.contains("resumo falhas n=1 empty=0 clipboard_failed=0 inject_failed=1 "), "{text}");
        assert!(text.contains("resumo hands_free n=1 p50=600 max=600"), "{text}");
        assert!(text.contains("resumo longas n=1 p50=1500 max=1500"), "{text}");
        assert!(text.contains("resumo apos_pausa n=1 max=480 engine_p50=300"), "{text}");
        assert!(text.contains("resumo seguidos n=2 p50=450 p90=470 "), "{text}");
        let rows = ["primeira", "falhas", "hands_free", "longas", "apos_pausa", "seguidos"];
        let total: u64 = rows
            .iter()
            .map(|r| {
                let l = line_with(text.clone(), format!("resumo {r} n="));
                l.split_whitespace().nth(2).unwrap().trim_start_matches("n=").parse::<u64>().unwrap()
            })
            .sum();
        assert_eq!(total, 7);
    }

    #[test]
    fn summary_rows_have_the_names_of_criterion_5_in_order() {
        let mut s = Session::new();
        s.set_header(header(cuda()));
        for j in scenario(twenty(140, 100), three(650, 100)) {
            s.push(j);
        }
        let text = s.render();
        let tail: Vec<&str> = text.lines().skip_while(|l| !l.starts_with("resumo ")).collect();
        assert_eq!(
            tail[0],
            "resumo seguidos n=20 p50=140 p90=140 p95=140 max=140 hook_p90=5 stop_p90=5 ui_p90=5 rs_p90=5 \
wait_p90=5 engine_p50=100 engine_p90=100 text_p90=5 paste_p90=10 gap_p90=5"
        );
        assert_eq!(tail[1], "resumo apos_pausa n=3 max=650 engine_p50=100");
        assert_eq!(tail[2], "resumo primeira n=1 total_ms=900");
        assert_eq!(tail[3], "resumo longas n=0 p50=- max=-");
        assert_eq!(tail[4], "resumo hands_free n=0 p50=- max=-");
        assert_eq!(tail[5], "resumo falhas n=0 empty=0 clipboard_failed=0 inject_failed=0 skipped_elevated=0 engine_failed=0");
        assert_eq!(tail[6], "meta_a=sim meta_b=sim");
        assert_eq!(tail[7], "decisao=R0");
        assert_eq!(tail.len(), 8);
    }

    // ---------------------------------------------------------------- criterion 6

    #[test]
    fn observe_device_reads_cuda_and_vulkan_lines_and_cleans_the_name() {
        assert_eq!(
            observe_device("  Device 0: NVIDIA GeForce RTX 4070 Ti, compute capability 8.9, VMM: yes"),
            Some("NVIDIA GeForce RTX 4070 Ti".to_owned())
        );
        assert_eq!(
            observe_device("ggml_vulkan: 0 = NVIDIA GeForce RTX 4070 Ti (NVIDIA) | uma: 0 | fp16: 1"),
            Some("NVIDIA GeForce RTX 4070 Ti".to_owned())
        );
        assert_eq!(observe_device("whisper_model_load: loading model"), None);
        assert_eq!(observe_device("Device 0: C:\\gpu/x<y>, compute capability 1"), Some("Cgpuxy".to_owned()));
        let long = format!("Device 1: {}, compute capability 9", "A".repeat(100));
        assert_eq!(observe_device(&long).map(|g| g.len()), Some(64));
    }

    // the only test that calls note_log: the counters are process-wide
    #[test]
    fn note_log_counts_lines_loads_and_keeps_the_first_gpu() {
        let start = counters();
        assert_eq!(gpu_name(), None);
        note_log("whisper_backend_init_gpu: using CUDA0 backend");
        note_log("  Device 0: NVIDIA GeForce RTX 4070 Ti, compute capability 8.9, VMM: yes");
        note_log("ggml_vulkan: 0 = Other GPU (X) | uma: 0");
        note_log("whisper_model_load: loading model");
        note_log("whisper_vad_init: Loading VAD model from somewhere");
        note_log("nothing to see");
        let d = counters().since(&start);
        assert_eq!((d.wlog, d.loads, d.vad_loads), (6, 1, 1));
        assert_eq!(gpu_name().as_deref(), Some("NVIDIA GeForce RTX 4070 Ti"));
        let mid = counters();
        note_log("a line with no match");
        let d = counters().since(&mid);
        assert_eq!((d.wlog, d.loads, d.vad_loads), (1, 0, 0));
        assert_eq!(gpu_name().as_deref(), Some("NVIDIA GeForce RTX 4070 Ti"));
    }

    #[test]
    fn ms_truncates() {
        assert_eq!(ms(std::time::Duration::from_micros(1_999)), 1);
    }

    // ---------------------------------------------------------------- criterion 7, one test per rule

    #[test]
    fn rule_r1_any_backend_not_cuda_even_when_both_metas_hold() {
        let jobs = scenario(twenty(140, 100), three(650, 100));
        assert_eq!(decide(&cuda(), &jobs), Rule::R0);
        for b in [Backend::Named("Vulkan0".to_owned()), Backend::Named("CPU".to_owned()), Backend::CpuFallback, Backend::Null] {
            assert_eq!(decide(&b, &jobs), Rule::R1);
        }
        let mut s = Session::new();
        s.set_header(header(Backend::Named("Vulkan0".to_owned())));
        for j in jobs {
            s.push(j);
        }
        assert!(s.render().ends_with("decisao=R1\n"));
    }

    #[test]
    fn rule_incompleto_with_19_seguidos_or_2_apos_pausa() {
        let mut seg = twenty(140, 100);
        seg.pop();
        assert_eq!(decide(&cuda(), &scenario(seg, three(650, 100))), Rule::Incompleto);
        assert_eq!(decide(&cuda(), &scenario(twenty(140, 100), three(650, 100)[..2].to_vec())), Rule::Incompleto);
        assert_eq!(Rule::Incompleto.name(), "incompleto");
    }

    #[test]
    fn rule_r0_when_meta_a_and_meta_b_hold() {
        assert_eq!(decide(&cuda(), &scenario(twenty(700, 100), three(700, 100))), Rule::R0);
    }

    #[test]
    fn rule_r2_a_model_load_in_a_seguidos_or_apos_pausa_job() {
        let mut seg = twenty(800, 100);
        seg[4].loads = 1;
        assert_eq!(decide(&cuda(), &scenario(seg, three(650, 100))), Rule::R2);
        let mut apos = three(800, 100);
        apos[2].loads = 2;
        assert_eq!(decide(&cuda(), &scenario(twenty(140, 100), apos)), Rule::R2);
    }

    #[test]
    fn rule_r3_boundary_150_against_100_is_not_r3_and_151_is() {
        assert_eq!(decide(&cuda(), &scenario(twenty(140, 100), three(800, 150))), Rule::R6);
        assert_eq!(decide(&cuda(), &scenario(twenty(140, 100), three(800, 151))), Rule::R3);
        // meta A must hold for R3
        assert_eq!(decide(&cuda(), &scenario(twenty(800, 100), three(800, 151))), Rule::R5);
    }

    #[test]
    fn rule_r4_boundary_engine_p90_600_is_not_r4_and_601_is() {
        assert_eq!(decide(&cuda(), &scenario(twenty(640, 600), three(800, 100))), Rule::R6);
        assert_eq!(decide(&cuda(), &scenario(twenty(641, 601), three(800, 100))), Rule::R4);
    }

    #[test]
    fn rule_r5_boundary_a_stage_p90_of_30_is_not_r5_and_31_is() {
        let with_hook = |hook: u64| -> Vec<Job> {
            twenty(140, 100)
                .into_iter()
                .map(|mut j| {
                    j.hook_ms = Some(hook);
                    j
                })
                .collect()
        };
        assert_eq!(decide(&cuda(), &scenario(with_hook(30), three(800, 100))), Rule::R6);
        assert_eq!(decide(&cuda(), &scenario(with_hook(31), three(800, 100))), Rule::R5);
        // gap 30 against 31: total = engine + 35 + gap
        assert_eq!(decide(&cuda(), &scenario(twenty(165, 100), three(800, 100))), Rule::R6);
        assert_eq!(decide(&cuda(), &scenario(twenty(166, 100), three(800, 100))), Rule::R5);
    }

    #[test]
    fn rule_r6_when_nothing_else_holds() {
        assert_eq!(decide(&cuda(), &scenario(twenty(140, 100), three(800, 100))), Rule::R6);
        assert_eq!(Rule::R6.name(), "R6");
    }
}
