//! koga benchmark suite (Phase K / Section 15).
//!
//! Measures the terminal data path with p50/p95/p99 latency percentiles
//! and throughput numbers, and writes results to JSON. Run with:
//!
//!     cargo run --release -p koga-bench -- [--json out.json]
//!
//! All measurements are wall-clock on this machine; record the environment
//! (CPU, OS) alongside results when comparing. These are koga-internal
//! numbers — no comparison against other terminals is claimed without
//! running them in the same environment.

use std::time::{Duration, Instant};

use koga_core::grid::Line;
use koga_core::grid::Point;
use koga_core::search;
use koga_core::selection::{Selection, SelectionKind};
use koga_core::terminal::Terminal;
use koga_protocol::Processor;

#[derive(Default, Clone, Debug)]
struct Stats {
    name: String,
    iterations: u64,
    total: Duration,
    samples: Vec<Duration>,
    bytes: u64,
}

impl Stats {
    fn new(name: &str) -> Stats {
        Stats {
            name: name.to_string(),
            ..Default::default()
        }
    }

    fn record(&mut self, d: Duration) {
        self.iterations += 1;
        self.total += d;
        self.samples.push(d);
    }

    fn percentile(&self, p: f64) -> Duration {
        if self.samples.is_empty() {
            return Duration::ZERO;
        }
        let mut s = self.samples.clone();
        s.sort();
        let idx = ((s.len() as f64 - 1.0) * p) as usize;
        s[idx.min(s.len() - 1)]
    }

    fn report(&self) {
        let avg = if self.iterations > 0 {
            self.total / self.iterations as u32
        } else {
            Duration::ZERO
        };
        println!(
            "{:28} iter={:7} avg={:9} p50={:9} p95={:9} p99={:9} {}",
            self.name,
            self.iterations,
            fmt_dur(avg),
            fmt_dur(self.percentile(0.50)),
            fmt_dur(self.percentile(0.95)),
            fmt_dur(self.percentile(0.99)),
            if self.bytes > 0 {
                format!(
                    "{:.1} MB/s",
                    self.bytes as f64 / self.total.as_secs_f64() / 1e6
                )
            } else {
                String::new()
            }
        );
    }

    fn to_json(&self) -> String {
        let avg = if self.iterations > 0 {
            self.total.as_secs_f64() / self.iterations as f64
        } else {
            0.0
        };
        format!(
            "{{\"name\":\"{}\",\"iterations\":{},\"avg_seconds\":{:.9},\"p50_seconds\":{:.9},\"p95_seconds\":{:.9},\"p99_seconds\":{:.9},\"bytes\":{},\"mb_per_s\":{:.2}}}",
            self.name,
            self.iterations,
            avg,
            self.percentile(0.50).as_secs_f64(),
            self.percentile(0.95).as_secs_f64(),
            self.percentile(0.99).as_secs_f64(),
            self.bytes,
            if self.total.as_secs_f64() > 0.0 {
                self.bytes as f64 / self.total.as_secs_f64() / 1e6
            } else {
                0.0
            },
        )
    }
}

fn fmt_dur(d: Duration) -> String {
    if d.as_secs_f64() < 0.001 {
        format!("{:.1}us", d.as_secs_f64() * 1e6)
    } else if d.as_secs_f64() < 1.0 {
        format!("{:.2}ms", d.as_secs_f64() * 1e3)
    } else {
        format!("{:.3}s", d.as_secs_f64())
    }
}

/// Generate a realistic mixed workload: text, SGR colors, cursor moves,
/// erases — similar to a build log or `cat` of a source file.
fn mixed_workload(lines: usize, cols: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..lines {
        out.extend_from_slice(b"\x1b[36m");
        out.extend_from_slice(format!("{i:5} ").as_bytes());
        out.extend_from_slice(b"\x1b[0m");
        let text = format!(
            "fn function_{i}(x: usize) -> usize {{ x.checked_add(1).unwrap_or(0) }} // comment {i}\r\n"
        );
        let mut n = 0;
        for b in text.bytes() {
            out.push(b);
            n += 1;
            if n > cols {
                break;
            }
        }
        if i % 7 == 0 {
            out.extend_from_slice(b"\x1b[1;33mwarning:\x1b[0m something\r\n");
        }
        if i % 13 == 0 {
            out.extend_from_slice(b"\x1b[K\x1b[2K");
        }
    }
    out
}

fn bench_parser_throughput(stats: &mut Vec<Stats>) {
    let data = mixed_workload(20_000, 100);
    let mb = data.len() as f64 / 1e6;
    let mut s = Stats::new("parser mixed workload");
    s.bytes = data.len() as u64;
    // One long run for throughput.
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 10_000);
    let start = Instant::now();
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
        let _ = t.take_response();
    }
    let elapsed = start.elapsed();
    s.record(elapsed);
    println!(
        "  parser throughput: {:.1} MB/s ({:.1} MB in {})",
        mb / elapsed.as_secs_f64(),
        mb,
        fmt_dur(elapsed)
    );
    stats.push(s);

    // Per-chunk latency distribution (64KiB chunks).
    let mut s = Stats::new("parser 64KiB chunk latency");
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 10_000);
    for chunk in data.chunks(64 * 1024) {
        let start = Instant::now();
        p.feed(chunk, &mut t);
        let _ = t.take_response();
        s.record(start.elapsed());
    }
    stats.push(s);
}

fn bench_plain_text(stats: &mut Vec<Stats>) {
    let line = format!("{}\r\n", "x".repeat(99));
    let data = line.repeat(50_000).into_bytes();
    let mut s = Stats::new("plain text print");
    s.bytes = data.len() as u64;
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 10_000);
    let start = Instant::now();
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }
    s.record(start.elapsed());
    stats.push(s);
}

fn bench_unicode(stats: &mut Vec<Stats>) {
    // CJK + emoji + combining marks workload.
    let mut data = String::new();
    for i in 0..20_000 {
        data.push_str(&format!(
            "日本語テキスト {i} 👨\u{200D}👩\u{200D}👧\u{200D}👦 e\u{0301} 🇯🇵 漢字カタカナひらがな ABC\r\n"
        ));
    }
    let bytes = data.into_bytes();
    let mut s = Stats::new("unicode CJK+emoji print");
    s.bytes = bytes.len() as u64;
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 10_000);
    let start = Instant::now();
    for chunk in bytes.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }
    s.record(start.elapsed());
    stats.push(s);
}

fn bench_sgr_heavy(stats: &mut Vec<Stats>) {
    // Every character colored differently: worst case for attribute changes.
    let mut data = Vec::new();
    for i in 0..200_000u32 {
        data.extend_from_slice(format!("\x1b[38;5;{}mX", i % 256).as_bytes());
    }
    let mut s = Stats::new("SGR per-character color");
    s.bytes = data.len() as u64;
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 1_000);
    let start = Instant::now();
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }
    s.record(start.elapsed());
    stats.push(s);
}

fn bench_scrollback(stats: &mut Vec<Stats>) {
    // Fill 100k lines of scrollback, then measure scroll and search.
    let mut t = Terminal::new(100, 40, 100_000);
    let mut p = Processor::new();
    let line = format!("{}\r\n", "y".repeat(99));
    let data = line.repeat(100_000).into_bytes();
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }
    println!(
        "  scrollback filled: {} lines history",
        t.grid().history_size()
    );

    let mut s = Stats::new("scrollback fill 100k lines");
    s.bytes = data.len() as u64;
    // Re-measure fill on a fresh terminal for the record.
    let mut t2 = Terminal::new(100, 40, 100_000);
    let mut p2 = Processor::new();
    let start = Instant::now();
    for chunk in data.chunks(64 * 1024) {
        p2.feed(chunk, &mut t2);
    }
    s.record(start.elapsed());
    stats.push(s);

    // Search over the full scrollback.
    let mut s = Stats::new("search 100k lines (miss)");
    for _ in 0..5 {
        let start = Instant::now();
        let matches = search::find_all(t.grid(), "nonexistent-needle-xyz", false);
        s.record(start.elapsed());
        assert!(matches.is_empty());
    }
    stats.push(s);

    let mut s = Stats::new("search 100k lines (hit)");
    for _ in 0..5 {
        let start = Instant::now();
        let matches = search::find_all(t.grid(), "yyyy", false);
        s.record(start.elapsed());
        assert!(!matches.is_empty());
    }
    stats.push(s);

    // The GUI's capped search (SEARCH_MATCH_CAP = 1000): stops early
    // once the cap is exceeded, bounding latency for hit-heavy queries.
    let mut s = Stats::new("search 100k lines (hit, capped 1000)");
    for _ in 0..5 {
        let start = Instant::now();
        let matches = search::find_all_limited(t.grid(), "yyyy", false, 1001);
        s.record(start.elapsed());
        assert!(matches.len() <= 1001);
    }
    stats.push(s);

    // Selection copy across the whole buffer.
    let mut s = Stats::new("selection copy 100k lines");
    for _ in 0..5 {
        let start = Instant::now();
        let sel = Selection::new(
            Point::new(Line(-(t.grid().history_size() as isize) + 1), 0),
            Point::new(Line(39), 99),
            SelectionKind::Simple,
        );
        let text = sel.to_text(t.grid());
        s.record(start.elapsed());
        assert!(!text.is_empty());
    }
    stats.push(s);
}

fn bench_resize_reflow(stats: &mut Vec<Stats>) {
    let mut t = Terminal::new(100, 40, 10_000);
    let mut p = Processor::new();
    let data = mixed_workload(5_000, 100);
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }

    let mut s = Stats::new("resize+reflow 100->60 cols");
    for i in 0..20 {
        let cols = if i % 2 == 0 { 60 } else { 100 };
        let start = Instant::now();
        t.resize(cols, 40);
        s.record(start.elapsed());
    }
    stats.push(s);
}

fn bench_grid_ops(stats: &mut Vec<Stats>) {
    let mut t = Terminal::new(200, 50, 10_000);
    let mut p = Processor::new();
    let data = mixed_workload(2_000, 200);
    for chunk in data.chunks(64 * 1024) {
        p.feed(chunk, &mut t);
    }

    let mut s = Stats::new("scroll_up full screen");
    for _ in 0..1000 {
        let start = Instant::now();
        t.scroll_up(1);
        s.record(start.elapsed());
    }
    stats.push(s);

    let mut s = Stats::new("erase_display(2)");
    for _ in 0..1000 {
        let start = Instant::now();
        t.erase_display(2);
        s.record(start.elapsed());
    }
    stats.push(s);
}

fn bench_fragmented_input(stats: &mut Vec<Stats>) {
    // Byte-at-a-time feeding: worst case for parser state machines.
    let data = mixed_workload(2_000, 100);
    let mut s = Stats::new("parser byte-at-a-time");
    s.bytes = data.len() as u64;
    let mut p = Processor::new();
    let mut t = Terminal::new(100, 40, 10_000);
    let start = Instant::now();
    for b in &data {
        p.feed(&[*b], &mut t);
    }
    s.record(start.elapsed());
    stats.push(s);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let json_path = args
        .windows(2)
        .find(|w| w[0] == "--json")
        .map(|w| w[1].clone());

    println!("koga benchmark suite");
    println!("  os:   {}", std::env::consts::OS);
    println!("  arch: {}", std::env::consts::ARCH);
    println!(
        "  cpu:  {}",
        std::env::var("KOGA_BENCH_CPU").unwrap_or_else(|_| "unknown (set KOGA_BENCH_CPU)".into())
    );
    println!();

    let mut stats: Vec<Stats> = Vec::new();
    bench_parser_throughput(&mut stats);
    bench_plain_text(&mut stats);
    bench_unicode(&mut stats);
    bench_sgr_heavy(&mut stats);
    bench_fragmented_input(&mut stats);
    bench_scrollback(&mut stats);
    bench_resize_reflow(&mut stats);
    bench_grid_ops(&mut stats);

    println!();
    for s in &stats {
        s.report();
    }

    if let Some(path) = json_path {
        let body = stats
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",\n");
        let env = format!(
            "{{\"os\":\"{}\",\"arch\":\"{}\",\"cpu\":\"{}\"}}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::env::var("KOGA_BENCH_CPU").unwrap_or_else(|_| "unknown".into())
        );
        let out = format!("{{\"environment\":{env},\"benchmarks\":[\n{body}\n]}}");
        std::fs::write(&path, out).expect("write json");
        println!("\nwrote {path}");
    }
}
