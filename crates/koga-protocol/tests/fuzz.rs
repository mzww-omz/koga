//! Deterministic fuzz and property-based invariant tests (Phase III P3.39/40).
//!
//! cargo-fuzz/libfuzzer is not available in the offline development
//! environment, so these tests use a seeded xorshift PRNG to generate
//! adversarial input deterministically. Every run with the same seed
//! produces the same byte stream, so any failure is exactly reproducible
//! (the seed is printed in the panic message). This complements — and
//! does not replace — true coverage-guided fuzzing; if cargo-fuzz becomes
//! available, these generators can be reused as fuzz targets.
//!
//! Invariants checked after every feed (they must hold for ANY input,
//! including malicious PTY output):
//!   1. No panic, no hang (the test itself would fail/timeout).
//!   2. Cursor stays within the screen bounds.
//!   3. Grid dimensions match the terminal dimensions.
//!   4. Scrollback never exceeds its configured limit.
//!   5. Every row has exactly `cols` cells.
//!   6. Wide-char spacers are always preceded by a wide-char cell.
//!   7. Parser output does not depend on read fragmentation.

use koga_core::cell::Flags;
use koga_core::grid::Line;
use koga_core::terminal::Terminal;
use koga_protocol::Processor;

/// xorshift64* — small, fast, deterministic.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Generate an adversarial byte stream: mixture of printable text, C0
/// controls, CSI/OSC/DCS escape sequences (sometimes unterminated),
/// multi-byte UTF-8 (sometimes split), and invalid UTF-8 bytes.
fn gen_bytes(rng: &mut Rng, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        match rng.below(12) {
            // printable ASCII run
            0..=3 => {
                let n = 1 + rng.below(24) as usize;
                for _ in 0..n {
                    out.push(0x20 + rng.below(95) as u8);
                }
            }
            // C0 controls
            4 => out.push([0x07, 0x08, 0x09, 0x0a, 0x0d, 0x0e, 0x0f][rng.below(7) as usize]),
            // CSI sequence with random params and final byte
            5..=6 => {
                out.extend_from_slice(b"\x1b[");
                let params = rng.below(6);
                for _ in 0..params {
                    match rng.below(4) {
                        0 => out.push(b'0' + rng.below(10) as u8),
                        1 => out.push(b';'),
                        2 => out.push(b'?'),
                        _ => out.push(b'>'),
                    }
                }
                // final byte: letters, @, `, ~, or nothing (unterminated)
                if rng.below(4) != 0 {
                    out.push(b"ABCDHJKSTfghlmnrq\"'$"[rng.below(16) as usize]);
                }
            }
            // OSC, sometimes unterminated, sometimes huge-ish
            7 => {
                out.extend_from_slice(b"\x1b]");
                out.push(b'0' + rng.below(10) as u8);
                out.push(b';');
                let n = rng.below(40) as usize;
                for _ in 0..n {
                    out.push(0x20 + rng.below(95) as u8);
                }
                match rng.below(3) {
                    0 => out.push(0x07),                   // BEL terminator
                    1 => out.extend_from_slice(b"\x1b\\"), // ST terminator
                    _ => {}                                // unterminated
                }
            }
            // DCS / SOS / PM / APC
            8 => {
                out.extend_from_slice(b"\x1bP");
                let n = rng.below(16) as usize;
                for _ in 0..n {
                    out.push(rng.below(256) as u8);
                }
                if rng.below(2) == 0 {
                    out.extend_from_slice(b"\x1b\\");
                }
            }
            // multi-byte UTF-8 (CJK / emoji / combining)
            9 => {
                let samples: [&[u8]; 5] = [
                    "日".as_bytes(),
                    "あ".as_bytes(),
                    "🙂".as_bytes(),
                    "e\u{0301}".as_bytes(), // e + combining acute
                    "한".as_bytes(),
                ];
                out.extend_from_slice(samples[rng.below(5) as usize]);
            }
            // ESC alone or two-byte escapes
            10 => {
                out.push(0x1b);
                if rng.below(2) == 0 {
                    out.push(b"()#%+"[rng.below(5) as usize]);
                    out.push(0x30 + rng.below(10) as u8);
                }
            }
            // invalid UTF-8 / stray high bytes
            _ => out.push(0x80 + rng.below(0x80) as u8),
        }
    }
    out.truncate(len);
    out
}

/// Check all structural invariants; panics with context on violation.
/// Dimensions are read from the terminal itself: `Terminal::new` and
/// `resize` clamp to cols >= 2, rows >= 1, so the requested size is not
/// necessarily the actual size.
fn check_invariants(term: &Terminal, ctx: &str) {
    let cols = term.cols();
    let rows = term.rows();
    let cursor = term.cursor();
    assert!(
        cursor.point.line.0 >= 0 && (cursor.point.line.0 as usize) < rows,
        "{ctx}: cursor line {} out of bounds (rows={rows})",
        cursor.point.line.0
    );
    assert!(
        cursor.point.col < cols,
        "{ctx}: cursor col {} out of bounds (cols={cols})",
        cursor.point.col
    );
    let grid = term.grid();
    assert_eq!(grid.cols(), cols, "{ctx}: grid cols mismatch");
    assert_eq!(grid.screen_lines(), rows, "{ctx}: grid rows mismatch");
    assert!(
        grid.history_size() <= grid.max_history(),
        "{ctx}: history {} exceeds max {}",
        grid.history_size(),
        grid.max_history()
    );
    for i in 0..rows {
        let row = grid.screen_line(Line(i as isize));
        assert_eq!(row.len(), cols, "{ctx}: screen row {i} len {}", row.len());
        check_wide_consistency(row.cells(), cols, &format!("{ctx}: screen row {i}"));
    }
    for i in 0..grid.history_size() {
        // History lines are indexed negatively: Line(-1) is newest.
        if let Some(row) = grid.history_line(Line(-(i as isize) - 1)) {
            assert_eq!(row.len(), cols, "{ctx}: history row {i} len {}", row.len());
            check_wide_consistency(row.cells(), cols, &format!("{ctx}: history row {i}"));
        }
    }
}

fn check_wide_consistency(cells: &[koga_core::Cell], cols: usize, ctx: &str) {
    for (i, cell) in cells.iter().enumerate() {
        if cell.flags.contains(Flags::WIDE_SPACER) {
            assert!(
                i > 0 && cells[i - 1].flags.contains(Flags::WIDE_CHAR),
                "{ctx}: WIDE_SPACER at col {i} without preceding WIDE_CHAR (cols={cols})"
            );
        }
        if cell.flags.contains(Flags::WIDE_CHAR) {
            assert!(
                i + 1 < cols && cells[i + 1].flags.contains(Flags::WIDE_SPACER),
                "{ctx}: WIDE_CHAR at col {i} without following WIDE_SPACER (cols={cols})"
            );
        }
    }
}

/// Snapshot of everything that must be fragmentation-independent.
fn snapshot(term: &Terminal, rows: usize) -> (Vec<String>, (isize, usize), usize) {
    let grid = term.grid();
    let mut lines = Vec::with_capacity(rows);
    for i in 0..rows {
        lines.push(grid.screen_line(Line(i as isize)).text());
    }
    let c = term.cursor();
    (lines, (c.point.line.0, c.point.col), grid.history_size())
}

#[test]
fn fuzz_random_bytes_preserve_invariants() {
    // Multiple seeds; each iteration feeds several KB of adversarial
    // input in random-sized chunks and checks invariants after each.
    for seed in 1..=8u64 {
        let mut rng = Rng::new(seed);
        let cols = 20 + rng.below(100) as usize;
        let rows = 5 + rng.below(40) as usize;
        let mut term = Terminal::new(cols, rows, 200);
        let mut proc = Processor::new();
        for round in 0..12 {
            let data = gen_bytes(&mut rng, 512);
            // random chunking, including 1-byte chunks
            let mut pos = 0;
            while pos < data.len() {
                let n = 1 + rng.below(37) as usize;
                let end = (pos + n).min(data.len());
                proc.feed(&data[pos..end], &mut term);
                pos = end;
                check_invariants(&term, &format!("seed={seed} round={round} pos={pos}"));
            }
            // responses must stay bounded too
            let _ = term.take_response();
        }
    }
}

#[test]
fn fuzz_fragmentation_independence() {
    // The same byte stream fed whole vs. in random chunks must produce
    // identical terminal state.
    for seed in 100..=107u64 {
        let mut rng = Rng::new(seed);
        let cols = 40;
        let rows = 10;
        let data = gen_bytes(&mut rng, 2048);

        let mut whole_term = Terminal::new(cols, rows, 200);
        let mut whole_proc = Processor::new();
        whole_proc.feed(&data, &mut whole_term);

        let mut chunk_term = Terminal::new(cols, rows, 200);
        let mut chunk_proc = Processor::new();
        let mut pos = 0;
        while pos < data.len() {
            let n = 1 + rng.below(13) as usize;
            let end = (pos + n).min(data.len());
            chunk_proc.feed(&data[pos..end], &mut chunk_term);
            pos = end;
        }

        assert_eq!(
            snapshot(&whole_term, rows),
            snapshot(&chunk_term, rows),
            "seed={seed}: fragmentation changed terminal state"
        );
    }
}

#[test]
fn fuzz_resize_preserves_invariants() {
    // Random output interleaved with random resizes.
    for seed in 200..=205u64 {
        let mut rng = Rng::new(seed);
        let mut cols = 80usize;
        let mut rows = 24usize;
        let mut term = Terminal::new(cols, rows, 500);
        let mut proc = Processor::new();
        for round in 0..40 {
            let data = gen_bytes(&mut rng, 256);
            proc.feed(&data, &mut term);
            check_invariants(&term, &format!("seed={seed} round={round} pre-resize"));
            if rng.below(3) == 0 {
                cols = 10 + rng.below(120) as usize;
                rows = 3 + rng.below(50) as usize;
                term.resize(cols, rows);
                check_invariants(
                    &term,
                    &format!("seed={seed} round={round} post-resize {cols}x{rows}"),
                );
            }
        }
    }
}

#[test]
fn fuzz_extreme_sizes() {
    // Tiny and large grids must not panic or corrupt state.
    for (cols, rows) in [(1usize, 1usize), (2, 1), (1, 2), (500, 200)] {
        let mut rng = Rng::new(999);
        let mut term = Terminal::new(cols, rows, 100);
        let mut proc = Processor::new();
        for round in 0..6 {
            let data = gen_bytes(&mut rng, 512);
            proc.feed(&data, &mut term);
            check_invariants(&term, &format!("{cols}x{rows} round={round}"));
        }
        term.resize(cols.saturating_sub(1).max(1), rows);
        check_invariants(&term, "shrink");
    }
}

#[test]
fn fuzz_osc_bounded() {
    // An unterminated OSC must not grow memory without bound: feed a
    // multi-MB OSC payload and confirm the parser stays responsive and
    // the terminal intact.
    let mut term = Terminal::new(80, 24, 100);
    let mut proc = Processor::new();
    let mut big = Vec::new();
    big.extend_from_slice(b"\x1b]52;c;");
    big.extend(std::iter::repeat_n(b'A', 4 * 1024 * 1024));
    // feed in chunks like a real PTY would deliver it
    for chunk in big.chunks(8192) {
        proc.feed(chunk, &mut term);
    }
    check_invariants(&term, "big-osc");
    // terminal must still process normal input afterwards
    proc.feed(b"\x1b\\after", &mut term);
    check_invariants(&term, "big-osc-after");
}

#[test]
fn repro_orphan_wide_spacer() {
    // Wide pair at cols 3-4, then a wide char written at col 2 clobbers
    // col 3 (the pair's first half) and must also clear the spacer at 4.
    let mut term = Terminal::new(10, 5, 100);
    let mut proc = Processor::new();
    proc.feed(b"\x1b[1;4H\xe3\x81\x82", &mut term); // CUP 1,4 + 'あ'
    proc.feed(b"\x1b[1;3H\xe3\x81\x82", &mut term); // CUP 1,3 + 'あ'
    let row = term.grid().screen_line(koga_core::grid::Line(0));
    let cells = row.cells();
    for (i, c) in cells.iter().enumerate() {
        eprintln!("col {i}: {:?} flags={:?}", c.c, c.flags);
    }
    assert!(
        !cells[4].flags.contains(Flags::WIDE_SPACER),
        "orphan WIDE_SPACER at col 4"
    );
}

/// Heavy variant: many more seeds/rounds. Run explicitly with
/// `cargo test -p koga-protocol --test fuzz -- --ignored` (takes a few
/// minutes); the default run stays fast for CI.
#[test]
#[ignore]
fn fuzz_intensive() {
    for seed in 1..=64u64 {
        let mut rng = Rng::new(seed);
        let cols = 20 + rng.below(100) as usize;
        let rows = 5 + rng.below(40) as usize;
        let mut term = Terminal::new(cols, rows, 200);
        let mut proc = Processor::new();
        for round in 0..24 {
            let data = gen_bytes(&mut rng, 1024);
            let mut pos = 0;
            while pos < data.len() {
                let n = 1 + rng.below(37) as usize;
                let end = (pos + n).min(data.len());
                proc.feed(&data[pos..end], &mut term);
                pos = end;
                check_invariants(&term, &format!("seed={seed} round={round} pos={pos}"));
            }
            let _ = term.take_response();
            if rng.below(4) == 0 {
                let c = 10 + rng.below(120) as usize;
                let r = 3 + rng.below(50) as usize;
                term.resize(c, r);
                check_invariants(&term, &format!("seed={seed} round={round} resize {c}x{r}"));
            }
        }
    }
}
