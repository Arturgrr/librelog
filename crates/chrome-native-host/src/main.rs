use std::io;

fn main() {
    let mut stdout = io::stdout().lock();
    let Some(origin) = chrome_native_host::extension_origin(std::env::args().skip(1)) else {
        eprintln!("expected to be started by a browser for Librelog's extension");
        std::process::exit(2);
    };
    let Some(dir) = chrome_native_host::endpoint_dir() else {
        eprintln!("data directory not found");
        std::process::exit(1);
    };
    if let Err(error) = chrome_native_host::run(io::stdin(), &mut stdout, &dir, &origin) {
        eprintln!("native host stopped: {error}");
    }
}
