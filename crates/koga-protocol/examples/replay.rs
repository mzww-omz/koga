//! Fixed-size, byte-fragmented replay. First line is zero-based row and column.
use koga_core::{Line, Terminal};
use koga_protocol::Processor;
use std::io::{self, Read};

fn main() -> io::Result<()> {
    let mut terminal = Terminal::new(80, 24, 1000);
    let mut processor = Processor::new();
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    for byte in bytes {
        processor.feed(&[byte], &mut terminal);
    }
    let cursor = terminal.cursor().point;
    println!("{} {}", cursor.line.0, cursor.col);
    for line in 0..24 {
        println!(
            "{}",
            terminal.grid().screen_line(Line(line)).text().trim_end()
        );
    }
    Ok(())
}
