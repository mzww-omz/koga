//! End-to-end graphics protocol tests (Phase IV): SIXEL, iTerm2
//! OSC 1337, and Kitty graphics through the full Processor pipeline,
//! including fragmented delivery.
//!
//! Runs only with the `images` feature (PNG decoding), which GUI
//! builds enable.
#![cfg(feature = "images")]

use koga_core::terminal::Terminal;
use koga_protocol::Processor;

fn feed(p: &mut Processor, t: &mut Terminal, data: &[u8]) {
    p.feed(data, t);
}

/// Generate a real PNG with the image crate (width x height, solid
/// color) so decoder tests use valid data.
fn make_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, image::ImageFormat::Png)
        .expect("encode png");
    buf.into_inner()
}

fn b64(data: &[u8]) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[test]
fn sixel_end_to_end() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // 4x6 red column via SIXEL DCS.
    let data = b"\x1bPq\"1;1;4;6#1;2;100;0;0#1~\x1b\\";
    feed(&mut p, &mut t, data);
    assert_eq!(t.image_count(), 1, "SIXEL image stored");
    assert_eq!(t.placement_count(), 1, "SIXEL image placed");
    let resolved = t.resolved_placements();
    assert_eq!(resolved.len(), 1);
    assert_eq!((resolved[0].image.width, resolved[0].image.height), (4, 6));
    assert_eq!(&resolved[0].image.rgba[0..4], &[255, 0, 0, 255]);
}

#[test]
fn sixel_fragmented_delivery() {
    let data = b"\x1bPq\"1;1;4;6#1;2;100;0;0#1~\x1b\\";
    // Feed byte-by-byte: result must be identical.
    let mut p1 = Processor::new();
    let mut t1 = Terminal::new(80, 24, 100);
    feed(&mut p1, &mut t1, data);
    let mut p2 = Processor::new();
    let mut t2 = Terminal::new(80, 24, 100);
    for b in data {
        feed(&mut p2, &mut t2, &[*b]);
    }
    assert_eq!(t1.image_count(), t2.image_count());
    let r1 = t1.resolved_placements();
    let r2 = t2.resolved_placements();
    assert_eq!(r1.len(), r2.len());
    assert_eq!(r1[0].image.rgba, r2[0].image.rgba);
}

#[test]
fn sixel_malformed_dropped_safely() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, b"\x1bPq\"1;1;99999;99999#1~\x1b\\");
    assert_eq!(t.image_count(), 0, "oversized SIXEL rejected");
    // Terminal still works afterwards.
    feed(&mut p, &mut t, b"OK");
    assert_eq!(
        t.grid()
            .screen_line(koga_core::grid::Line(0))
            .text()
            .trim_end(),
        "OK"
    );
}

#[test]
fn iterm2_inline_png() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let png = make_png(1, 1, [255, 0, 0, 255]);
    let cmd = format!("\x1b]1337;File=inline=1;width=2;height=2:{}\x07", b64(&png));
    feed(&mut p, &mut t, cmd.as_bytes());
    assert_eq!(t.image_count(), 1, "iTerm2 image stored");
    let resolved = t.resolved_placements();
    assert_eq!(resolved.len(), 1);
    assert_eq!((resolved[0].image.width, resolved[0].image.height), (1, 1));
}

#[test]
fn iterm2_download_not_implemented() {
    // inline=0 (download) must not store anything.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let png = make_png(1, 1, [255, 0, 0, 255]);
    let cmd = format!("\x1b]1337;File=inline=0:{}\x07", b64(&png));
    feed(&mut p, &mut t, cmd.as_bytes());
    assert_eq!(t.image_count(), 0);
}

#[test]
fn iterm2_corrupted_payload_dropped() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(
        &mut p,
        &mut t,
        b"\x1b]1337;File=inline=1:!!!notbase64!!!\x07",
    );
    assert_eq!(t.image_count(), 0);
    feed(&mut p, &mut t, b"\x1b]1337;File=inline=1:AAAA\x07"); // valid b64, not an image
    assert_eq!(t.image_count(), 0);
}

#[test]
fn kitty_raw_rgba_transmit_and_display() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // 2x1 RGBA: red pixel + green pixel.
    let raw: Vec<u8> = vec![255, 0, 0, 255, 0, 255, 0, 255];
    let cmd = format!("\x1b_Ga=T,f=100,s=2,v=1,c=2,r=1;{}\x1b\\", b64(&raw));
    feed(&mut p, &mut t, cmd.as_bytes());
    assert_eq!(t.image_count(), 1);
    let resolved = t.resolved_placements();
    assert_eq!(resolved.len(), 1);
    assert_eq!(&resolved[0].image.rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&resolved[0].image.rgba[4..8], &[0, 255, 0, 255]);
    // No response on success.
    assert!(t.take_response().is_empty());
}

#[test]
fn kitty_store_only_no_placement() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let raw: Vec<u8> = vec![255, 0, 0, 255];
    let cmd = format!("\x1b_Ga=t,f=100,s=1,v=1;{}\x1b\\", b64(&raw));
    feed(&mut p, &mut t, cmd.as_bytes());
    assert_eq!(t.image_count(), 1, "stored");
    assert_eq!(t.placement_count(), 0, "a=t does not display");
}

#[test]
fn kitty_chunked_transmission() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let raw: Vec<u8> = vec![255, 0, 0, 255, 0, 255, 0, 255];
    let b = b64(&raw);
    let (first, second) = b.split_at(b.len() / 2);
    let cmd1 = format!("\x1b_Ga=T,f=100,s=2,v=1,m=1;{}\x1b\\", first);
    let cmd2 = format!("\x1b_Gm=0;{}\x1b\\", second);
    feed(&mut p, &mut t, cmd1.as_bytes());
    assert_eq!(t.image_count(), 0, "not complete yet");
    feed(&mut p, &mut t, cmd2.as_bytes());
    assert_eq!(t.image_count(), 1, "chunked transfer completed");
    assert_eq!(t.placement_count(), 1);
}

#[test]
fn kitty_delete_all() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let raw: Vec<u8> = vec![255, 0, 0, 255];
    let cmd = format!("\x1b_Ga=T,f=100,s=1,v=1;{}\x1b\\", b64(&raw));
    feed(&mut p, &mut t, cmd.as_bytes());
    assert_eq!(t.image_count(), 1);
    feed(&mut p, &mut t, b"\x1b_Ga=d,d=A\x1b\\");
    assert_eq!(t.image_count(), 0, "delete all frees images");
    assert_eq!(t.placement_count(), 0);
}

#[test]
fn kitty_apc_fragmented_across_feeds() {
    let raw: Vec<u8> = vec![255, 0, 0, 255];
    let cmd = format!("\x1b_Ga=T,f=100,s=1,v=1;{}\x1b\\", b64(&raw));
    let mut p1 = Processor::new();
    let mut t1 = Terminal::new(80, 24, 100);
    feed(&mut p1, &mut t1, cmd.as_bytes());
    let mut p2 = Processor::new();
    let mut t2 = Terminal::new(80, 24, 100);
    for b in cmd.as_bytes() {
        feed(&mut p2, &mut t2, &[*b]);
    }
    assert_eq!(t1.image_count(), t2.image_count());
    assert_eq!(t1.placement_count(), t2.placement_count());
}

#[test]
fn images_scroll_with_content() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let data = b"\x1bPq\"1;1;4;6#1;2;100;0;0#1~\x1b\\";
    feed(&mut p, &mut t, data);
    assert_eq!(t.resolved_placements().len(), 1);
    // Scroll the image into history.
    for _ in 0..30 {
        feed(&mut p, &mut t, b"\n");
    }
    let resolved = t.resolved_placements();
    assert_eq!(resolved.len(), 1, "image still tracked in scrollback");
    assert!(resolved[0].line.0 < 0, "image line moved into history");
}

#[test]
fn images_hidden_on_alternate_screen() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let data = b"\x1bPq\"1;1;4;6#1;2;100;0;0#1~\x1b\\";
    feed(&mut p, &mut t, data);
    feed(&mut p, &mut t, b"\x1b[?1049h");
    assert_eq!(t.resolved_placements().len(), 0, "hidden on alt screen");
    feed(&mut p, &mut t, b"\x1b[?1049l");
    assert_eq!(t.resolved_placements().len(), 1, "visible again");
}
