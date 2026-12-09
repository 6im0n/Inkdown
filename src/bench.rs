//! Benchmark run, compiled only with `--features bench` and driven by assets/bench-run.sh.
//! Prints `bench <key> <value>` lines on stderr, then quits.

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::*;

static START: OnceLock<Instant> = OnceLock::new();
const EDITS: usize = 40;

/// Call first thing in main().
pub fn start() {
    START.get_or_init(Instant::now);
}

fn out(key: &str, value: impl std::fmt::Display) {
    eprintln!("bench {key} {value}");
}

/// CPU time of every thread of the process, in ns.
fn cpu_ns() -> u64 {
    std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("schedstat")).ok())
        .filter_map(|s| s.split_whitespace().next()?.parse::<u64>().ok())
        .sum()
}

/// Rss, Pss and private memory in MiB.
fn memory(label: &str) {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let kb = |key: &str| -> f64 {
        text.lines()
            .filter(|l| l.starts_with(key))
            .filter_map(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
            .sum()
    };
    out(&format!("{label}-rss-mib"), format!("{:.1}", kb("Rss:") / 1024.0));
    out(&format!("{label}-pss-mib"), format!("{:.1}", kb("Pss:") / 1024.0));
    out(&format!("{label}-private-mib"), format!("{:.1}", (kb("Private_Clean:") + kb("Private_Dirty:")) / 1024.0));
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn stats(key: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    let pick = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    out(&format!("{key}-median-ms"), format!("{:.2}", pick(0.5)));
    out(&format!("{key}-p95-ms"), format!("{:.2}", pick(0.95)));
    out(&format!("{key}-max-ms"), format!("{:.2}", pick(1.0)));
}

/// Counts painted frames and remembers when the last one ended.
struct Frames {
    count: Cell<u64>,
    last: Cell<Option<Instant>>,
}

impl Frames {
    /// Wait for the frame after the current one; returns when it was painted.
    async fn next(&self) -> Instant {
        let seen = self.count.get();
        while self.count.get() == seen {
            glib::timeout_future(Duration::from_millis(1)).await;
        }
        self.last.get().unwrap()
    }
}

pub fn run(win: &Rc<Window>) {
    let frames = Rc::new(Frames { count: Cell::new(0), last: Cell::new(None) });
    if let Some(clock) = win.window.frame_clock() {
        let frames = frames.clone();
        clock.connect_after_paint(move |_| {
            frames.count.set(frames.count.get() + 1);
            frames.last.set(Some(Instant::now()));
        });
    }
    let win = win.clone();
    glib::MainContext::default().spawn_local(async move {
        frames.next().await;
        let since_main = START.get().map_or(0.0, |s| ms(s.elapsed()));
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        out("first-frame-epoch-ns", epoch);
        out("main-to-first-frame-ms", format!("{since_main:.1}"));
        let tab = win.tab().unwrap();

        glib::timeout_future(Duration::from_millis(1500)).await;
        memory("loaded");

        let (cpu, t) = (cpu_ns(), Instant::now());
        glib::timeout_future(Duration::from_secs(5)).await;
        out("idle-cpu-percent", format!("{:.3}", (cpu_ns() - cpu) as f64 / t.elapsed().as_nanos() as f64 * 100.0));
        out("idle-frames", frames.count.get());

        // Full render from scratch, as on open or a theme change.
        let t = Instant::now();
        tab.rich.reset();
        tab.render();
        let rendered = Instant::now();
        out("full-render-ms", format!("{:.1}", ms(rendered - t)));
        out("full-render-paint-ms", format!("{:.1}", ms(frames.next().await - rendered)));

        // Typing in Split mode: one character at the end of the middle line, 10 per second.
        win.modes.set_active_name(Some("split"));
        glib::timeout_future(Duration::from_millis(500)).await;
        let (mut render, mut paint) = (Vec::new(), Vec::new());
        let (cpu, t) = (cpu_ns(), Instant::now());
        for _ in 0..EDITS {
            let line = tab.buffer.line_count() / 2;
            let mut at = tab.buffer.iter_at_line(line).unwrap_or(tab.buffer.end_iter());
            if !at.ends_line() {
                at.forward_to_line_end();
            }
            let start = Instant::now();
            tab.buffer.insert(&mut at, "x");
            // Render now instead of after the 30 ms typing debounce, to time it alone.
            if let Some(id) = tab.render_timer.take() {
                id.remove();
            }
            tab.render();
            let rendered = Instant::now();
            render.push(ms(rendered - start));
            paint.push(ms(frames.next().await - rendered));
            glib::timeout_future(Duration::from_millis(100)).await;
        }
        out("edit-cpu-ms-per-edit", format!("{:.2}", (cpu_ns() - cpu) as f64 / 1e6 / EDITS as f64));
        out("edit-wall-s", format!("{:.1}", t.elapsed().as_secs_f64()));
        stats("edit-render", render);
        stats("edit-paint", paint);

        // Scrolling the rich view from top to bottom, one page per frame.
        win.modes.set_active_name(Some("rich"));
        glib::timeout_future(Duration::from_millis(500)).await;
        let adj = tab.preview_scroll.vadjustment();
        adj.set_value(0.0);
        glib::timeout_future(Duration::from_millis(200)).await;
        let (cpu, t, first) = (cpu_ns(), Instant::now(), frames.count.get());
        let mut steps = 0;
        while adj.value() + adj.page_size() < adj.upper() - 1.0 && steps < 300 {
            adj.set_value(adj.value() + adj.page_size());
            frames.next().await;
            steps += 1;
        }
        let painted = frames.count.get() - first;
        out("scroll-pages", steps);
        out("scroll-ms-per-frame", format!("{:.2}", ms(t.elapsed()) / painted.max(1) as f64));
        out("scroll-cpu-ms-per-frame", format!("{:.2}", (cpu_ns() - cpu) as f64 / 1e6 / painted.max(1) as f64));

        glib::timeout_future(Duration::from_millis(500)).await;
        memory("end");
        out("done", 1);
        win.window.application().unwrap().quit();
    });
}
