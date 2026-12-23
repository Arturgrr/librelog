//! Shows words in the focused text field as they would be dictated, then
//! commits them, or removes them with `--cancel`; `--ibus` goes through IBus.
//! For checking a desktop: `cargo run -p wayland-input --example type_live`.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() {
    use wayland_input::{ibus, typing};

    const SHOWN: [&str; 3] = ["the build", "the build is green", "the build is gone"];
    let has = |flag: &str| std::env::args().any(|arg| arg == flag);
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(700));
    let cancel = has("--cancel");
    let committed = if has("--ibus") {
        match ibus::Typing::begin().await {
            Err(error) => Err(error),
            Ok(mut typing) => {
                for text in SHOWN {
                    println!("show: {:?}", typing.show(text).await);
                    pause().await;
                }
                if cancel {
                    typing.cancel().await;
                    return println!("cancelled");
                }
                Ok(typing.commit("The build is green.").await)
            }
        }
    } else {
        match typing::Typing::begin() {
            Err(error) => Err(error),
            Ok(mut typing) => {
                for text in SHOWN {
                    println!("show: {:?}", typing.show(text));
                    pause().await;
                }
                if cancel {
                    drop(typing);
                    return println!("cancelled");
                }
                Ok(typing.commit("The build is green."))
            }
        }
    };
    println!("committed: {committed:?}");
}
