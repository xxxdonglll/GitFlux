//! Opt-in timings from main(). Never include paths, repository names or Git output.
use std::{
    fs,
    io::Write,
    sync::{Mutex, OnceLock},
    time::Instant,
};
struct Trace {
    start: Instant,
    file: Mutex<fs::File>,
}
static TRACE: OnceLock<Trace> = OnceLock::new();
pub fn init() {
    let start = Instant::now();
    if std::env::var_os("GITFLUX_TIMINGS").is_none() {
        return;
    }
    let Some(home) = std::env::var_os("GITFLUX_HOME") else {
        return;
    };
    let filename =
        std::path::PathBuf::from(home).join(format!("timings-{}.csv", std::process::id()));
    if let Ok(mut file) = fs::File::create_new(filename) {
        let _ = writeln!(file, "event,from_main_ms,unix_ms,staged,unstaged,scroll_y");
        let _ = TRACE.set(Trace {
            start,
            file: Mutex::new(file),
        });
    }
}
pub fn mark(event: &str) {
    record(event, None);
}
pub fn enabled() -> bool {
    TRACE.get().is_some()
}
pub fn frame(staged: usize, unstaged: usize) {
    record("file_rows_next_frame", Some((staged, unstaged)));
}
pub fn status(staged: usize, unstaged: usize) {
    record("status_loaded", Some((staged, unstaged)));
}
pub fn viewport(scale: f32, width: f32, height: f32) {
    record(
        &format!(
            "viewport_{}x{}_{}pct",
            width.round(),
            height.round(),
            (scale * 100.).round()
        ),
        None,
    )
}
fn record(event: &str, counts: Option<(usize, usize)>) {
    if let Some(trace) = TRACE.get() {
        let ms = trace.start.elapsed().as_secs_f64() * 1000.;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        let columns = counts
            .map(|(a, b)| format!("{a},{b}"))
            .unwrap_or_else(|| ",".to_owned());
        if let Ok(mut file) = trace.file.lock() {
            let _ = writeln!(file, "{event},{ms:.2},{now:.3},{columns},");
        }
    }
}
pub struct ScrollSample(f64, f32);
pub fn scroll_sample(samples: &mut Vec<ScrollSample>, y: f32) {
    if let Some(trace) = TRACE.get() {
        if samples.is_empty() {
            samples.reserve(5400);
        }
        samples.push(ScrollSample(trace.start.elapsed().as_secs_f64() * 1000., y));
    }
}
/// Keep disk I/O outside the measured scroll. Capture the end before flushing.
pub fn end_scroll(samples: &[ScrollSample]) {
    if let Some(trace) = TRACE.get() {
        let ms = trace.start.elapsed().as_secs_f64() * 1000.;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        if let Ok(mut file) = trace.file.lock() {
            let mut out = std::io::BufWriter::new(&mut *file);
            for &ScrollSample(t, y) in samples {
                let _ = writeln!(out, "scroll_frame,{t:.2},{:.3},,,{y:.3}", now - (ms - t));
            }
            let _ = writeln!(out, "scroll_end,{ms:.2},{now:.3},,,");
        }
    }
}
