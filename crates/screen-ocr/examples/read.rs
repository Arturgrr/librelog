//! Reads a picture file, or the window in front (`--features window`) without one.

fn main() {
    let options = screen_ocr::Options {
        languages: vec!["pt".into(), "en".into()],
        timeout: None,
    };
    let image = match std::env::args().nth(1) {
        Some(path) => image::open(path).expect("a picture").to_rgba8(),
        #[cfg(feature = "window")]
        None => {
            let window = screen_ocr::window::front().expect("a window in front");
            println!("{window:?}");
            screen_ocr::window::picture(&window).expect("its picture")
        }
        #[cfg(not(feature = "window"))]
        None => panic!("name a picture"),
    };
    let started = std::time::Instant::now();
    let read = screen_ocr::recognize(&image, &options);
    println!("{:?}", started.elapsed());
    match read {
        Ok(read) => {
            for line in read.lines {
                println!("{:?} {:?} {}", line.rect, line.confidence, line.text);
            }
        }
        Err(error) => println!("{error}"),
    }
}
