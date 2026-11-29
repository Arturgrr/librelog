//! Caps Lock as a dictation shortcut. A press is the AlphaShift lock turning
//! on, which the event tap sees; the lock is then forced off again through
//! the `IOHIDSystem` parameter connection, so typing never stays uppercase
//! and every press turns it on anew. A Caps Lock remapped to Control or
//! Escape changes no AlphaShift, so it never dictates. The key's light is a
//! keyboard LED output element (HID page 0x08, usage 0x02), written on its
//! own so it can show a recording while typing stays lowercase; macOS gives
//! it only to an app with Input Monitoring, and without it the light stays
//! macOS's. Ported from Hex's `src/caps_lock_dictation.rs` and
//! `src/caps_lock_dictation/macos.rs` (MIT, © 2026 Christopher Langton),
//! using its AlphaShift-only press gate.

use std::{
    ffi::{c_char, c_void},
    ptr,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

/// `kHIDPage_LEDs`.
const LED_USAGE_PAGE: i32 = 0x08;
/// `kHIDUsage_LED_CapsLock`.
const CAPS_LOCK_LED_USAGE: i32 = 0x02;
/// `kHIDPage_GenericDesktop`.
const GENERIC_DESKTOP_USAGE_PAGE: i32 = 0x01;
/// `kHIDUsage_GD_Keyboard`.
const KEYBOARD_USAGE: i32 = 0x06;
const HID_OPTIONS_NONE: u32 = 0;
/// `kIOHIDRequestTypeListenEvent`.
const IOHID_REQUEST_TYPE_LISTEN_EVENT: u32 = 1;
/// `kIOHIDAccessTypeGranted`.
const IOHID_ACCESS_TYPE_GRANTED: u32 = 0;
/// `kIOHIDParamConnectType`.
const IOHID_PARAM_CONNECT_TYPE: u32 = 1;
/// `kIOHIDCapsLockState`.
const CAPS_LOCK_LOCK_STATE: i32 = 1;
/// `kIOMainPortDefault`.
const MAIN_PORT_DEFAULT: u32 = 0;
const IO_RETURN_SUCCESS: i32 = 0;
/// `kCFNumberSInt32Type`.
const CF_NUMBER_SINT32: isize = 3;
/// `kCFStringEncodingUTF8`.
const CF_STRING_UTF8: u32 = 0x0800_0100;
/// `kCGEventSourceStateHIDSystemState`.
const HID_SYSTEM_STATE: i32 = 1;
/// `kCGEventFlagMaskAlphaShift`.
const ALPHA_SHIFT: u64 = 1 << 16;
/// Re-read the keyboards this often, so a keyboard plugged in later joins.
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
/// A stuck IOKit call must not keep the shortcuts from being reconfigured.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Which AlphaShift changes are presses. The lock is forced off after each
/// press, so a press is an on edge; the off edge that reset produces is
/// Librelog's own and is dropped.
#[derive(Debug, Default)]
pub struct CapsLockGate {
    last: bool,
    resetting: bool,
}

impl CapsLockGate {
    pub fn new(on: bool) -> Self {
        Self {
            last: on,
            resetting: false,
        }
    }

    /// An AlphaShift observation from the event tap: whether it is a press.
    pub fn edge(&mut self, on: bool) -> bool {
        let resetting = std::mem::take(&mut self.resetting);
        let changed = std::mem::replace(&mut self.last, on) != on;
        changed && on && !resetting
    }

    /// The lock is about to be forced off.
    pub fn resetting(&mut self) {
        self.resetting = true;
    }

    /// The reset finished: the lock is off, or no reset edge is coming.
    pub fn reset(&mut self, succeeded: bool) {
        if succeeded {
            self.last = false;
        } else {
            self.resetting = false;
        }
    }
}

enum Command {
    Light(bool),
    LockOff,
    Shutdown,
}

/// While it lives, presses of Caps Lock dictate instead of locking, and the
/// light shows what [`CapsLock::set_light`] says. Dropping it turns the
/// light off and leaves the lock off.
pub struct CapsLock {
    gate: Arc<Mutex<CapsLockGate>>,
    commands: Sender<Command>,
    done: Mutex<Receiver<()>>,
}

impl CapsLock {
    pub fn start() -> Self {
        let on = unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) } & ALPHA_SHIFT != 0;
        let gate = Arc::new(Mutex::new(CapsLockGate::new(on)));
        let (commands, receiver) = mpsc::channel();
        let (done_sender, done) = mpsc::sync_channel(1);
        let worker_gate = gate.clone();
        let spawned = thread::Builder::new()
            .name("shortcut-macos-caps-lock".into())
            .spawn(move || run(receiver, worker_gate, done_sender));
        if let Err(error) = spawned {
            eprintln!("could not start the Caps Lock light worker: {error}");
        }
        Self {
            gate,
            commands,
            done: Mutex::new(done),
        }
    }

    /// An AlphaShift change the event tap saw: whether Caps Lock was
    /// pressed. The lock is forced off again either way.
    pub fn edge(&self, on: bool) -> bool {
        let pressed = self.gate.lock().unwrap_or_else(|e| e.into_inner()).edge(on);
        if on {
            let _ = self.commands.send(Command::LockOff);
        }
        pressed
    }

    pub fn set_light(&self, on: bool) {
        let _ = self.commands.send(Command::Light(on));
    }
}

impl Drop for CapsLock {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        // A worker stuck in IOKit detaches; it still clears the light and
        // the lock before it exits.
        let done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        let _ = done.recv_timeout(SHUTDOWN_TIMEOUT);
    }
}

fn run(commands: Receiver<Command>, gate: Arc<Mutex<CapsLockGate>>, done: SyncSender<()>) {
    let mut output = LedOutput::open(gate);
    let mut light = false;
    loop {
        match commands.recv_timeout(REFRESH_INTERVAL) {
            Ok(Command::Light(on)) => {
                light = on;
                output.write(on);
            }
            Ok(Command::LockOff) => {
                output.lock_off();
                output.write(light);
            }
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    output.write_now(false);
    output.lock_off();
    let _ = done.send(());
}

struct LedElement {
    device: *mut c_void,
    element: *mut c_void,
}

impl Drop for LedElement {
    fn drop(&mut self) {
        // SAFETY: each cached element holds one retain of its element and
        // one of its device, taken in `refresh`.
        unsafe {
            CFRelease(self.element);
            CFRelease(self.device);
        }
    }
}

/// The keyboards' Caps Lock LED elements and the `IOHIDSystem` connection,
/// used only on the worker thread.
struct LedOutput {
    gate: Arc<Mutex<CapsLockGate>>,
    manager: *mut c_void,
    system: Option<u32>,
    elements: Vec<LedElement>,
    refreshed_at: Instant,
}

impl LedOutput {
    fn open(gate: Arc<Mutex<CapsLockGate>>) -> Self {
        let mut output = Self {
            gate,
            manager: ptr::null_mut(),
            system: system_connection(),
            elements: Vec::new(),
            refreshed_at: Instant::now(),
        };
        output.refresh();
        output.lock_off();
        output.write_now(false);
        output
    }

    /// Recreates the manager and re-reads the keyboards, so one plugged in
    /// later is found; at most every [`REFRESH_INTERVAL`].
    fn refresh(&mut self) {
        self.elements.clear();
        self.close_manager();
        self.refreshed_at = Instant::now();
        // A read-only query: opening a keyboard manager without Input
        // Monitoring could prompt for it, so the light stays macOS's.
        if unsafe { IOHIDCheckAccess(IOHID_REQUEST_TYPE_LISTEN_EVENT) } != IOHID_ACCESS_TYPE_GRANTED
        {
            return;
        }
        // SAFETY: every IOKit and CoreFoundation object below is created
        // and released on this thread; the cached elements keep a retain.
        unsafe {
            let manager = IOHIDManagerCreate(ptr::null(), HID_OPTIONS_NONE);
            if manager.is_null() {
                return;
            }
            let matching = usage_dictionary(
                "DeviceUsagePage",
                GENERIC_DESKTOP_USAGE_PAGE,
                "DeviceUsage",
                KEYBOARD_USAGE,
            );
            IOHIDManagerSetDeviceMatching(manager, matching);
            CFRelease(matching);
            if IOHIDManagerOpen(manager, HID_OPTIONS_NONE) != IO_RETURN_SUCCESS {
                CFRelease(manager);
                return;
            }
            self.manager = manager;
            let devices = IOHIDManagerCopyDevices(manager);
            if devices.is_null() {
                return;
            }
            let led = usage_dictionary("UsagePage", LED_USAGE_PAGE, "Usage", CAPS_LOCK_LED_USAGE);
            let count = CFSetGetCount(devices).max(0) as usize;
            let mut values = vec![ptr::null_mut::<c_void>(); count];
            CFSetGetValues(devices, values.as_mut_ptr());
            for device in values.into_iter().filter(|device| !device.is_null()) {
                let elements = IOHIDDeviceCopyMatchingElements(device, led, 0);
                if elements.is_null() {
                    continue;
                }
                for index in 0..CFArrayGetCount(elements).max(0) {
                    let element = CFArrayGetValueAtIndex(elements, index);
                    if element.is_null()
                        || IOHIDElementGetUsagePage(element) != LED_USAGE_PAGE as u32
                        || IOHIDElementGetUsage(element) != CAPS_LOCK_LED_USAGE as u32
                    {
                        continue;
                    }
                    CFRetain(element);
                    CFRetain(device);
                    self.elements.push(LedElement { device, element });
                }
                CFRelease(elements);
            }
            CFRelease(led);
            CFRelease(devices);
        }
    }

    fn close_manager(&mut self) {
        if !self.manager.is_null() {
            // SAFETY: the manager was created and opened on this thread.
            unsafe {
                IOHIDManagerClose(self.manager, HID_OPTIONS_NONE);
                CFRelease(self.manager);
            }
            self.manager = ptr::null_mut();
        }
    }

    /// Forces the software Caps Lock state off. It moves the light too, so
    /// the caller writes the light again.
    fn lock_off(&mut self) {
        let Some(connection) = self.system else {
            return;
        };
        let gate = || self.gate.lock().unwrap_or_else(|e| e.into_inner());
        gate().resetting();
        // SAFETY: an open IOHIDParam user client.
        let status = unsafe { IOHIDSetModifierLockState(connection, CAPS_LOCK_LOCK_STATE, false) };
        gate().reset(status == IO_RETURN_SUCCESS);
    }

    fn write(&mut self, on: bool) {
        if self.refreshed_at.elapsed() >= REFRESH_INTERVAL {
            self.refresh();
        }
        self.write_now(on);
    }

    fn write_now(&mut self, on: bool) {
        let mut written = false;
        for element in &self.elements {
            // SAFETY: the element and its device are retained; the value is
            // created here and released after the write.
            unsafe {
                let value = IOHIDValueCreateWithIntegerValue(
                    ptr::null(),
                    element.element,
                    0,
                    isize::from(on),
                );
                if value.is_null() {
                    continue;
                }
                written |= IOHIDDeviceSetValue(element.device, element.element, value)
                    == IO_RETURN_SUCCESS;
                CFRelease(value);
            }
        }
        if !written {
            // A keyboard went away; the next refresh reads them again.
            self.elements.clear();
        }
    }
}

impl Drop for LedOutput {
    fn drop(&mut self) {
        self.elements.clear();
        self.close_manager();
        if let Some(connection) = self.system.take() {
            // SAFETY: opened by `system_connection`.
            unsafe { IOServiceClose(connection) };
        }
    }
}

/// A `{first: first_value, second: second_value}` matching dictionary; the
/// caller releases it.
unsafe fn usage_dictionary(
    first: &str,
    first_value: i32,
    second: &str,
    second_value: i32,
) -> *mut c_void {
    unsafe {
        let keys = [cf_string(first), cf_string(second)];
        let values = [
            CFNumberCreate(
                ptr::null(),
                CF_NUMBER_SINT32,
                (&first_value as *const i32).cast(),
            ),
            CFNumberCreate(
                ptr::null(),
                CF_NUMBER_SINT32,
                (&second_value as *const i32).cast(),
            ),
        ];
        let dictionary = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr().cast(),
            values.as_ptr().cast(),
            2,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        for object in keys.into_iter().chain(values) {
            CFRelease(object);
        }
        dictionary
    }
}

unsafe fn cf_string(text: &str) -> *mut c_void {
    let bytes: Vec<u8> = text.bytes().chain([0]).collect();
    unsafe { CFStringCreateWithCString(ptr::null(), bytes.as_ptr().cast(), CF_STRING_UTF8) }
}

fn system_connection() -> Option<u32> {
    // SAFETY: `IOServiceGetMatchingService` consumes the matching
    // dictionary; the service is released here and the connection closes
    // when the output drops.
    unsafe {
        let matching = IOServiceMatching(c"IOHIDSystem".as_ptr());
        if matching.is_null() {
            return None;
        }
        let service = IOServiceGetMatchingService(MAIN_PORT_DEFAULT, matching);
        if service == 0 {
            return None;
        }
        let mut connection = 0;
        let status = IOServiceOpen(
            service,
            mach_task_self_,
            IOHID_PARAM_CONNECT_TYPE,
            &mut connection,
        );
        IOObjectRelease(service);
        (status == IO_RETURN_SUCCESS).then_some(connection)
    }
}

#[repr(C)]
struct CFDictionaryCallBacks {
    _private: [u8; 0],
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDManagerCreate(allocator: *const c_void, options: u32) -> *mut c_void;
    fn IOHIDManagerSetDeviceMatching(manager: *mut c_void, matching: *const c_void);
    fn IOHIDManagerOpen(manager: *mut c_void, options: u32) -> i32;
    fn IOHIDManagerClose(manager: *mut c_void, options: u32) -> i32;
    fn IOHIDManagerCopyDevices(manager: *mut c_void) -> *mut c_void;
    fn IOHIDDeviceCopyMatchingElements(
        device: *mut c_void,
        matching: *const c_void,
        options: u32,
    ) -> *mut c_void;
    fn IOHIDElementGetUsagePage(element: *mut c_void) -> u32;
    fn IOHIDElementGetUsage(element: *mut c_void) -> u32;
    fn IOHIDDeviceSetValue(device: *mut c_void, element: *mut c_void, value: *mut c_void) -> i32;
    fn IOHIDValueCreateWithIntegerValue(
        allocator: *const c_void,
        element: *mut c_void,
        timestamp: u64,
        value: isize,
    ) -> *mut c_void;
    fn IOHIDCheckAccess(request_type: u32) -> u32;
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(
        service: u32,
        owning_task: u32,
        connect_type: u32,
        connection: *mut u32,
    ) -> i32;
    fn IOServiceClose(connection: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOHIDSetModifierLockState(handle: u32, lock_state: i32, state: bool) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFSetGetCount(set: *const c_void) -> isize;
    fn CFSetGetValues(set: *const c_void, values: *mut *mut c_void);
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *mut c_void;
    fn CFRetain(value: *const c_void) -> *const c_void;
    fn CFRelease(value: *const c_void);
    fn CFNumberCreate(allocator: *const c_void, kind: isize, value: *const c_void) -> *mut c_void;
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> *mut c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const CFDictionaryCallBacks,
        value_callbacks: *const CFDictionaryCallBacks,
    ) -> *mut c_void;

    static kCFTypeDictionaryKeyCallBacks: CFDictionaryCallBacks;
    static kCFTypeDictionaryValueCallBacks: CFDictionaryCallBacks;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

unsafe extern "C" {
    static mach_task_self_: u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_press_turns_the_lock_on_and_librelogs_own_reset_is_no_press() {
        let mut gate = CapsLockGate::new(false);
        assert!(gate.edge(true));
        gate.resetting();
        assert!(!gate.edge(false), "the reset's own off edge");
        gate.reset(true);
        assert!(!gate.edge(false), "no change");
        assert!(gate.edge(true), "the next press");

        let mut stuck = CapsLockGate::new(false);
        assert!(stuck.edge(true));
        stuck.resetting();
        stuck.reset(false);
        assert!(!stuck.edge(false), "a press turning a lock left on off");
    }
}
