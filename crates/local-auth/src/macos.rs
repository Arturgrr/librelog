use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};

pub fn available() -> bool {
    let context = unsafe { LAContext::new() };
    unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }.is_ok()
}

/// `reason` completes "Librelog is trying to …" and can't be empty. `reply`
/// gets whether it is them, on any thread.
pub fn authenticate(reason: &str, reply: impl Fn(bool) + Send + 'static) {
    let context = unsafe { LAContext::new() };
    if unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }.is_err() {
        reply(false);
        return;
    }

    let keep_alive = context.clone();
    let localized_reason = NSString::from_str(reason);
    let reply = RcBlock::new(move |success: Bool, _error: *mut NSError| {
        let _keep_alive = &keep_alive;
        reply(success.as_bool());
    });

    unsafe {
        context.evaluatePolicy_localizedReason_reply(
            LAPolicy::DeviceOwnerAuthentication,
            &localized_reason,
            &reply,
        );
    }
}
