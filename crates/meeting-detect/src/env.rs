use crate::DetectEvent;

pub trait Env: Clone + Send + Sync + 'static {
    fn emit(&self, event: DetectEvent);
    fn is_do_not_disturb(&self) -> bool;
    fn is_detect_enabled(&self) -> bool;
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Clone)]
    pub struct TestEnv {
        pub events: Arc<std::sync::Mutex<Vec<DetectEvent>>>,
        dnd: Arc<AtomicBool>,
        detect_enabled: Arc<AtomicBool>,
    }

    impl Default for TestEnv {
        fn default() -> Self {
            Self::new()
        }
    }

    impl TestEnv {
        pub fn new() -> Self {
            Self {
                events: Arc::new(std::sync::Mutex::new(Vec::new())),
                dnd: Arc::new(AtomicBool::new(false)),
                detect_enabled: Arc::new(AtomicBool::new(true)),
            }
        }

        pub fn set_dnd(&self, value: bool) {
            self.dnd.store(value, Ordering::Relaxed);
        }

        pub fn set_detect_enabled(&self, value: bool) {
            self.detect_enabled.store(value, Ordering::Relaxed);
        }
    }

    impl Env for TestEnv {
        fn emit(&self, event: DetectEvent) {
            self.events.lock().unwrap().push(event);
        }

        fn is_do_not_disturb(&self) -> bool {
            self.dnd.load(Ordering::Relaxed)
        }

        fn is_detect_enabled(&self) -> bool {
            self.detect_enabled.load(Ordering::Relaxed)
        }
    }
}
