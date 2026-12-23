//! Plays the filtered microphone into the driver's hidden output while an
//! app reads the driver's microphone.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CFString};

use crate::{Filter, Shared};

const MIC_UID: &str = "com.arturgrr.librelog.microphone";
const SINK_UID: &str = "com.arturgrr.librelog.microphone.sink";
const TICK: Duration = Duration::from_millis(250);

type ObjectId = u32;
type Status = i32;
type ProcId = *mut c_void;

const SYSTEM: ObjectId = 1;
const GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const OUTPUT: u32 = u32::from_be_bytes(*b"outp");
const UID_TO_DEVICE: u32 = u32::from_be_bytes(*b"uidd");
const IS_ALIVE: u32 = u32::from_be_bytes(*b"livn");
const IS_RUNNING_SOMEWHERE: u32 = u32::from_be_bytes(*b"gone");
const BUFFER_FRAMES: u32 = u32::from_be_bytes(*b"fsiz");

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
struct Buffer {
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

#[repr(C)]
struct BufferList {
    count: u32,
    buffers: [Buffer; 1],
}

type IoProc = unsafe extern "C" fn(
    ObjectId,
    *const c_void,
    *const BufferList,
    *const c_void,
    *mut BufferList,
    *const c_void,
    *mut c_void,
) -> Status;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: ObjectId,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> Status;
    fn AudioObjectSetPropertyData(
        object: ObjectId,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> Status;
    fn AudioDeviceCreateIOProcID(
        device: ObjectId,
        proc_: IoProc,
        client: *mut c_void,
        id: *mut ProcId,
    ) -> Status;
    fn AudioDeviceDestroyIOProcID(device: ObjectId, id: ProcId) -> Status;
    fn AudioDeviceStart(device: ObjectId, id: ProcId) -> Status;
    fn AudioDeviceStop(device: ObjectId, id: ProcId) -> Status;
}

fn device(uid: &str) -> Option<ObjectId> {
    let uid = CFString::from_str(uid);
    let raw = CFRetained::as_ptr(&uid).as_ptr().cast::<c_void>();
    let address = Address {
        selector: UID_TO_DEVICE,
        scope: GLOBAL,
        element: 0,
    };
    let mut found: ObjectId = 0;
    let mut size = size_of::<ObjectId>() as u32;
    // SAFETY: the qualifier is a live CFStringRef and `found` holds `size`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM,
            &address,
            size_of::<*const c_void>() as u32,
            (&raw const raw).cast(),
            &mut size,
            (&raw mut found).cast(),
        )
    };
    (status == 0 && found != 0).then_some(found)
}

/// Whether Core Audio has loaded the driver.
pub(crate) fn driver_loaded() -> bool {
    device(MIC_UID).is_some() && device(SINK_UID).is_some()
}

fn flag(device: ObjectId, selector: u32) -> bool {
    let address = Address {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` holds `size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &address,
            0,
            ptr::null(),
            &mut size,
            (&raw mut value).cast(),
        )
    };
    status == 0 && value != 0
}

struct Client {
    shared: Arc<Shared>,
    filter: Filter,
}

/// Runs on Core Audio's real-time thread.
unsafe extern "C" fn play(
    _: ObjectId,
    _: *const c_void,
    _: *const BufferList,
    _: *const c_void,
    out: *mut BufferList,
    _: *const c_void,
    client: *mut c_void,
) -> Status {
    // SAFETY: Core Audio passes the pointer given to
    // AudioDeviceCreateIOProcID, whose box outlives the proc, and calls it
    // from one thread at a time.
    let (Some(client), Some(out)) = (unsafe { client.cast::<Client>().as_mut() }, unsafe {
        out.as_mut()
    }) else {
        return 0;
    };
    let buffer = &mut out.buffers[0];
    if out.count == 0 || buffer.data.is_null() {
        return 0;
    }
    // The driver's sink is always mono Float32.
    let samples = buffer.bytes as usize / size_of::<f32>();
    // SAFETY: Core Audio owns `bytes` bytes at `data` for this call.
    let samples = unsafe { std::slice::from_raw_parts_mut(buffer.data.cast::<f32>(), samples) };
    client.shared.render(&mut client.filter, samples);
    0
}

struct Playing {
    device: ObjectId,
    id: ProcId,
    _client: Box<Client>,
}

impl Playing {
    fn start(device: ObjectId, shared: &Arc<Shared>) -> Result<Self, String> {
        let frames: u32 = 256;
        let address = Address {
            selector: BUFFER_FRAMES,
            scope: OUTPUT,
            element: 0,
        };
        // SAFETY: `frames` is a u32, as the property is. A refusal only
        // means more delay.
        unsafe {
            AudioObjectSetPropertyData(
                device,
                &address,
                0,
                ptr::null(),
                size_of::<u32>() as u32,
                (&raw const frames).cast(),
            )
        };
        shared.ring.clear();
        let mut client = Box::new(Client {
            shared: shared.clone(),
            filter: Filter::new(0),
        });
        let mut id: ProcId = ptr::null_mut();
        // SAFETY: the box lives in `Playing` until the proc is destroyed.
        let status =
            unsafe { AudioDeviceCreateIOProcID(device, play, (&raw mut *client).cast(), &mut id) };
        if status != 0 || id.is_null() {
            return Err(format!("Core Audio refused the microphone ({status})"));
        }
        let playing = Self {
            device,
            id,
            _client: client,
        };
        // SAFETY: both ids are valid here.
        match unsafe { AudioDeviceStart(device, id) } {
            0 => Ok(playing),
            status => Err(format!("Core Audio didn't start the microphone ({status})")),
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: created in `start`; the client box drops after this.
        unsafe {
            AudioDeviceStop(self.device, self.id);
            AudioDeviceDestroyIOProcID(self.device, self.id);
        }
    }
}

pub(crate) fn supervise(shared: &Arc<Shared>) {
    let mut playing: Option<Playing> = None;
    while shared.enabled() {
        let wanted = device(MIC_UID).is_some_and(|mic| flag(mic, IS_RUNNING_SOMEWHERE));
        if !wanted
            || playing
                .as_ref()
                .is_some_and(|on| !flag(on.device, IS_ALIVE))
        {
            playing = None;
        }
        if wanted && playing.is_none() {
            if let Some(sink) = device(SINK_UID) {
                match Playing::start(sink, shared) {
                    Ok(started) => {
                        playing = Some(started);
                        shared.set_problem(None);
                    }
                    Err(problem) => {
                        tracing::warn!(%problem, "virtual_microphone_failed");
                        shared.set_problem(Some(problem));
                    }
                }
            }
        }
        shared.wanted.store(playing.is_some(), Ordering::Release);
        std::thread::sleep(TICK);
    }
}
