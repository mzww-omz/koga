//! Compare same-size macOS window captures, including the window shadow.
fn main() {
    let mut args = std::env::args().skip(1);
    let load = |path: String| image::open(path).unwrap().to_rgb8();
    let before = load(args.next().expect("reference PNG"));
    let after = load(args.next().expect("candidate PNG"));
    assert_eq!(before.dimensions(), after.dimensions());
    let mut changed = 0;
    let mut blue = 0;
    let mut yellow = 0;
    for (a, b) in before.pixels().zip(after.pixels()) {
        if a.0.iter().zip(b.0).any(|(x, y)| x.abs_diff(y) > 4) {
            changed += 1;
        }
        if b.0
            .iter()
            .zip([20, 58, 86])
            .all(|(x, y)| x.abs_diff(y) <= 4)
        {
            blue += 1;
        }
        if b.0
            .iter()
            .zip([250, 220, 100])
            .all(|(x, y)| x.abs_diff(y) <= 4)
        {
            yellow += 1;
        }
    }
    println!("changed={changed} blue={blue} yellow={yellow}");
    assert!(blue > 0 && yellow > 0, "missing fixture colors");
    if let Some(max_changes) = args.next() {
        assert!(changed <= max_changes.parse().unwrap(), "pixel regression");
    }
}
