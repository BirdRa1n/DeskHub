//! Lists what the drivers find, twice.
#[cfg(windows)]
fn main() {
    for _ in 0..2 {
        let start = std::time::Instant::now();
        for device in hub_wdbm::poll(&[]) {
            println!("{device:?}");
        }
        println!("-- {:?}", start.elapsed());
    }
    hub_wdbm::shutdown();
}
#[cfg(not(windows))]
fn main() {}
