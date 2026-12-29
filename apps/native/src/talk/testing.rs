use futures::{FutureExt as _, future::BoxFuture};

use super::Speaker;

/// A voice that makes no sound.
pub struct Mute;

impl Speaker for Mute {
    fn can_speak(&self) -> bool {
        true
    }

    fn say(&self, _: String, _: String) -> BoxFuture<'static, Result<(), String>> {
        async { Ok(()) }.boxed()
    }

    fn hush(&self) {}
}
