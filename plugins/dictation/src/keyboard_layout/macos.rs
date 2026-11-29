//! Text Input Sources. TIS must be read on the main thread, which is also
//! where the distributed notification for a new input source arrives.

use std::ffi::{CStr, c_char, c_void};
use std::ptr;
use std::sync::Mutex;

use super::{Changes, KeyboardLayout, KeyboardLayoutSupport, KeyboardLayouts, Watch};

type Ref = *const c_void;

const UTF8: u32 = 0x0800_0100;
/// `CFNotificationSuspensionBehaviorDeliverImmediately`, so the change
/// arrives while Librelog is in the background.
const DELIVER_IMMEDIATELY: isize = 4;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> Ref;
    fn TISCreateInputSourceList(properties: Ref, include_all_installed: u8) -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    static kTISPropertyInputSourceID: Ref;
    static kTISPropertyLocalizedName: Ref;
    static kTISPropertyInputSourceCategory: Ref;
    static kTISCategoryKeyboardInputSource: Ref;
    static kTISPropertyInputSourceIsSelectCapable: Ref;
    static kTISNotifySelectedKeyboardInputSourceChanged: Ref;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFEqual(left: Ref, right: Ref) -> u8;
    fn CFBooleanGetValue(value: Ref) -> u8;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFStringGetLength(string: Ref) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(string: Ref, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFNotificationCenterGetDistributedCenter() -> Ref;
    fn CFNotificationCenterAddObserver(
        center: Ref,
        observer: Ref,
        callback: unsafe extern "C" fn(Ref, *mut c_void, Ref, Ref, Ref),
        name: Ref,
        object: Ref,
        suspension_behavior: isize,
    );
    fn CFNotificationCenterRemoveObserver(center: Ref, observer: Ref, name: Ref, object: Ref);
}

/// Owns a +1 CF value; property values read from it stay borrowed.
struct Owned(Ref);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: only create/copy results are wrapped in Owned.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// SAFETY: `value` is null or a live CFString.
unsafe fn cf_string(value: Ref) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: the buffer holds the most bytes the string can encode to.
    unsafe {
        let size = CFStringGetMaximumSizeForEncoding(CFStringGetLength(value), UTF8) + 1;
        let mut buffer = vec![0u8; usize::try_from(size).ok()?];
        if CFStringGetCString(value, buffer.as_mut_ptr().cast(), size, UTF8) == 0 {
            return None;
        }
        CStr::from_bytes_until_nul(&buffer)
            .ok()?
            .to_str()
            .ok()
            .map(str::to_owned)
    }
}

/// SAFETY: main thread; `source` is a live TIS input source.
unsafe fn string_property(source: Ref, key: Ref) -> Option<String> {
    unsafe { cf_string(TISGetInputSourceProperty(source, key)) }
}

/// SAFETY: main thread.
unsafe fn current() -> Option<String> {
    unsafe {
        let source = Owned(TISCopyCurrentKeyboardInputSource());
        if source.0.is_null() {
            return None;
        }
        string_property(source.0, kTISPropertyInputSourceID)
    }
}

/// Enabled, selectable keyboard sources; not every installed one or palette.
/// SAFETY: main thread.
unsafe fn enabled() -> Vec<KeyboardLayout> {
    unsafe {
        let sources = Owned(TISCreateInputSourceList(ptr::null(), 0));
        if sources.0.is_null() {
            return Vec::new();
        }
        let mut layouts = Vec::new();
        for index in 0..CFArrayGetCount(sources.0) {
            let source = CFArrayGetValueAtIndex(sources.0, index);
            let category = TISGetInputSourceProperty(source, kTISPropertyInputSourceCategory);
            let selectable =
                TISGetInputSourceProperty(source, kTISPropertyInputSourceIsSelectCapable);
            if category.is_null()
                || CFEqual(category, kTISCategoryKeyboardInputSource) == 0
                || selectable.is_null()
                || CFBooleanGetValue(selectable) == 0
            {
                continue;
            }
            if let (Some(id), Some(name)) = (
                string_property(source, kTISPropertyInputSourceID),
                string_property(source, kTISPropertyLocalizedName),
            ) {
                layouts.push(KeyboardLayout { id, name });
            }
        }
        layouts.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        layouts.dedup_by(|a, b| a.id == b.id);
        layouts
    }
}

pub(super) async fn layouts<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<KeyboardLayouts, String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        // SAFETY: on the main thread.
        let _ = sender.send(unsafe { (enabled(), current()) });
    })
    .map_err(|error| error.to_string())?;
    let (layouts, current) = receiver.await.map_err(|error| error.to_string())?;
    Ok(KeyboardLayouts {
        support: KeyboardLayoutSupport::Supported,
        layouts,
        current,
    })
}

type Emit = Box<dyn Fn(String) + Send>;

/// The one observer's reader, its address the observer token.
static OBSERVER: Mutex<Option<(Emit, Changes)>> = Mutex::new(None);

fn observer_token() -> Ref {
    (&OBSERVER as *const Mutex<_>).cast()
}

/// SAFETY: main thread.
unsafe fn report() {
    let id = unsafe { current() };
    let mut observer = OBSERVER.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((emit, changes)) = observer.as_mut()
        && let Some(id) = changes.take(id)
    {
        emit(id);
    }
}

unsafe extern "C" fn changed(_: Ref, _: *mut c_void, _: Ref, _: Ref, _: Ref) {
    // SAFETY: the distributed center delivers on the run loop that
    // registered the observer, the main one.
    unsafe { report() };
}

pub(super) fn watch<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    emit: impl Fn(String) + Send + 'static,
) -> Result<Watch, String> {
    *OBSERVER.lock().unwrap_or_else(|error| error.into_inner()) =
        Some((Box::new(emit), Changes::default()));
    app.run_on_main_thread(|| {
        // SAFETY: on the main thread; the token is a static's address, and
        // the observer is removed before another is added.
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                observer_token(),
                changed,
                kTISNotifySelectedKeyboardInputSourceChanged,
                ptr::null(),
                DELIVER_IMMEDIATELY,
            );
            report();
        }
    })
    .map_err(|error| error.to_string())?;
    let app = app.clone();
    Ok(Watch::new(move || {
        OBSERVER
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let _ = app.run_on_main_thread(|| {
            // SAFETY: on the main thread, with the token it was added with.
            unsafe {
                CFNotificationCenterRemoveObserver(
                    CFNotificationCenterGetDistributedCenter(),
                    observer_token(),
                    kTISNotifySelectedKeyboardInputSourceChanged,
                    ptr::null(),
                );
            }
        });
    }))
}
