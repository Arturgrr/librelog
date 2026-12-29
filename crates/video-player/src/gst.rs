//! The few functions of GStreamer that play a movie. The libraries are opened
//! when they are first wanted, so nothing is linked and a computer without them
//! only loses the player.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::Duration;

use libloading::os::unix::{Library, RTLD_GLOBAL, RTLD_NOW};

pub type Object = *mut c_void;

/// What to install, as the recorder of the screen says it.
pub const LACKING: &str = "Install GStreamer with a decoder for H.264: on Fedora `sudo dnf install gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugin-openh264`, on Debian or Ubuntu `sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav`.";

pub const PAUSED: c_int = 3;
pub const PLAYING: c_int = 4;
const NULL: c_int = 1;

const FORMAT_TIME: c_int = 3;
/// `GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE`.
const EXACTLY: c_int = 1 | 2;

const EOS: c_uint = 1;
const ERROR: c_uint = 1 << 1;
const ELEMENT: c_uint = 1 << 15;
const ASYNC_DONE: c_uint = 1 << 21;

/// `GstMessage` up to its kind.
#[repr(C)]
struct Message {
    mini: MiniObject,
    kind: c_uint,
}

/// `GstMiniObject`.
#[repr(C)]
struct MiniObject {
    kind: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: *mut c_void,
    dispose: *mut c_void,
    free: *mut c_void,
    private: c_uint,
    private_data: *mut c_void,
}

/// `GError`.
#[repr(C)]
struct Error {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

macro_rules! functions {
    ($($library:ident { $($name:ident: fn($($kind:ty),*) $(-> $result:ty)?;)* })*) => {
        pub struct Gst {
            $($($name: unsafe extern "C" fn($($kind),*) $(-> $result)?,)*)*
            g_object_set: unsafe extern "C" fn(Object, *const c_char, ...),
            // The functions are of these.
            _libraries: Libraries,
        }

        impl Gst {
            fn load(libraries: Libraries) -> Result<Self, libloading::Error> {
                // SAFETY: the types are those of the headers of GStreamer 1.
                unsafe {
                    Ok(Self {
                        $($($name: *libraries.$library.get(concat!(stringify!($name), "\0").as_bytes())?,)*)*
                        g_object_set: *libraries.core.get(b"g_object_set\0")?,
                        _libraries: libraries,
                    })
                }
            }
        }
    };
}

struct Libraries {
    core: Library,
    app: Library,
}

functions! {
    core {
        gst_init_check: fn(*mut c_int, *mut *mut *mut c_char, *mut *mut Error) -> c_int;
        gst_filename_to_uri: fn(*const c_char, *mut *mut Error) -> *mut c_char;
        gst_element_factory_make: fn(*const c_char, *const c_char) -> Object;
        gst_parse_bin_from_description: fn(*const c_char, c_int, *mut *mut Error) -> Object;
        gst_util_set_object_arg: fn(Object, *const c_char, *const c_char);
        gst_bin_get_by_name: fn(Object, *const c_char) -> Object;
        gst_object_ref_sink: fn(Object) -> Object;
        gst_object_unref: fn(Object);
        gst_mini_object_unref: fn(Object);
        gst_element_set_state: fn(Object, c_int) -> c_int;
        gst_element_seek_simple: fn(Object, c_int, c_int, i64) -> c_int;
        gst_element_query_position: fn(Object, c_int, *mut i64) -> c_int;
        gst_element_query_duration: fn(Object, c_int, *mut i64) -> c_int;
        gst_element_get_static_pad: fn(Object, *const c_char) -> Object;
        gst_pad_get_current_caps: fn(Object) -> Object;
        gst_element_get_bus: fn(Object) -> Object;
        gst_bus_timed_pop: fn(Object, u64) -> *mut Message;
        gst_message_parse_error: fn(*mut Message, *mut *mut Error, *mut *mut c_char);
        gst_message_get_structure: fn(*mut Message) -> Object;
        gst_structure_has_name: fn(Object, *const c_char) -> c_int;
        gst_structure_get_int: fn(Object, *const c_char, *mut c_int) -> c_int;
        gst_caps_get_structure: fn(Object, c_uint) -> Object;
        gst_sample_get_buffer: fn(Object) -> Object;
        gst_sample_get_caps: fn(Object) -> Object;
        gst_buffer_get_size: fn(Object) -> usize;
        gst_buffer_extract: fn(Object, usize, *mut c_void, usize) -> usize;
        g_error_free: fn(*mut Error);
        g_free: fn(*mut c_void);
    }
    app {
        gst_app_sink_try_pull_sample: fn(Object, u64) -> Object;
        gst_app_sink_try_pull_preroll: fn(Object, u64) -> Object;
    }
}

pub enum Told {
    Ended,
    Failed(String),
    /// A decoder, or something else that this movie needs, is not installed.
    Missing,
    /// It is where it was asked to go.
    Arrived,
    Other,
}

/// GStreamer, once it is started. The first time may take seconds: not for the
/// main thread.
pub fn gst() -> Result<&'static Gst, &'static str> {
    static GST: OnceLock<Result<Gst, String>> = OnceLock::new();
    GST.get_or_init(start).as_ref().map_err(String::as_str)
}

fn start() -> Result<Gst, String> {
    // Global, because its plugins look for these names.
    let open = |name: &str| {
        // SAFETY: opening GStreamer runs nothing of ours.
        unsafe { Library::open(Some(name), RTLD_NOW | RTLD_GLOBAL) }
            .map_err(|error| format!("{error}. {LACKING}"))
    };
    let libraries = Libraries {
        core: open("libgstreamer-1.0.so.0")?,
        app: open("libgstapp-1.0.so.0")?,
    };
    let gst = Gst::load(libraries).map_err(|error| error.to_string())?;
    let mut error = null_mut();
    // SAFETY: it takes no arguments, and gives the error away.
    let started = unsafe { (gst.gst_init_check)(null_mut(), null_mut(), &mut error) };
    if started == 0 {
        return Err(gst.words(error));
    }
    Ok(gst)
}

fn text(value: &str) -> CString {
    CString::new(value).unwrap_or_default()
}

/// Everything here is told to GStreamer from the one thread that plays.
impl Gst {
    fn words(&self, error: *mut Error) -> String {
        if error.is_null() {
            return String::new();
        }
        // SAFETY: an error that was given to us, with a text that ends in zero.
        unsafe {
            let message = (*error).message;
            let words = if message.is_null() {
                String::new()
            } else {
                CStr::from_ptr(message).to_string_lossy().into_owned()
            };
            (self.g_error_free)(error);
            words
        }
    }

    pub fn address(&self, path: &Path) -> Result<CString, String> {
        use std::os::unix::ffi::OsStrExt;
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let mut error = null_mut();
        // SAFETY: the text it returns is ours to free.
        unsafe {
            let address = (self.gst_filename_to_uri)(path.as_ptr(), &mut error);
            if address.is_null() {
                return Err(self.words(error));
            }
            let owned = CStr::from_ptr(address).to_owned();
            (self.g_free)(address.cast());
            Ok(owned)
        }
    }

    pub fn make(&self, factory: &str) -> Option<Object> {
        // SAFETY: a new element belongs to nobody until it is sunk.
        unsafe {
            let made = (self.gst_element_factory_make)(text(factory).as_ptr(), std::ptr::null());
            (!made.is_null()).then(|| (self.gst_object_ref_sink)(made))
        }
    }

    /// A part of a pipeline, belonging to nobody yet.
    pub fn part(&self, description: &str) -> Result<Object, String> {
        let mut error = null_mut();
        // SAFETY: as `make`. It may answer with both a part and an error.
        unsafe {
            let made =
                (self.gst_parse_bin_from_description)(text(description).as_ptr(), 1, &mut error);
            let words = self.words(error);
            if made.is_null() { Err(words) } else { Ok(made) }
        }
    }

    pub fn set(&self, object: Object, name: &str, value: &CStr) {
        // SAFETY: it reads both texts before it returns.
        unsafe { (self.gst_util_set_object_arg)(object, text(name).as_ptr(), value.as_ptr()) }
    }

    pub fn set_object(&self, object: Object, name: &str, value: Object) {
        // SAFETY: one property and its value, and the null that ends them.
        unsafe {
            (self.g_object_set)(
                object,
                text(name).as_ptr(),
                value,
                std::ptr::null::<c_char>(),
            );
        }
    }

    pub fn child(&self, bin: Object, name: &str) -> Option<Object> {
        // SAFETY: the reference it returns is ours to give back.
        let child = unsafe { (self.gst_bin_get_by_name)(bin, text(name).as_ptr()) };
        (!child.is_null()).then_some(child)
    }

    pub fn bus(&self, pipeline: Object) -> Option<Object> {
        // SAFETY: as `child`.
        let bus = unsafe { (self.gst_element_get_bus)(pipeline) };
        (!bus.is_null()).then_some(bus)
    }

    pub fn forget(&self, object: Object) {
        // SAFETY: called once for each reference that was kept.
        unsafe { (self.gst_object_unref)(object) }
    }

    /// False when it fails at once.
    pub fn turn(&self, pipeline: Object, state: c_int) -> bool {
        // SAFETY: a pipeline that is alive.
        unsafe { (self.gst_element_set_state)(pipeline, state) != 0 }
    }

    pub fn end(&self, pipeline: Object) {
        self.turn(pipeline, NULL);
        self.forget(pipeline);
    }

    pub fn seek(&self, pipeline: Object, to: Duration) -> bool {
        let to = i64::try_from(to.as_nanos()).unwrap_or(i64::MAX);
        // SAFETY: a pipeline that is alive.
        unsafe { (self.gst_element_seek_simple)(pipeline, FORMAT_TIME, EXACTLY, to) != 0 }
    }

    pub fn position(&self, pipeline: Object) -> Option<Duration> {
        self.time(pipeline, self.gst_element_query_position)
    }

    pub fn duration(&self, pipeline: Object) -> Option<Duration> {
        self.time(pipeline, self.gst_element_query_duration)
    }

    fn time(
        &self,
        pipeline: Object,
        ask: unsafe extern "C" fn(Object, c_int, *mut i64) -> c_int,
    ) -> Option<Duration> {
        let mut time = -1;
        // SAFETY: it only writes the time.
        let known = unsafe { ask(pipeline, FORMAT_TIME, &mut time) != 0 };
        let time = u64::try_from(time).ok().filter(|_| known)?;
        Some(Duration::from_nanos(time))
    }

    /// What the bus has to tell, waiting for it `within`.
    pub fn told(&self, bus: Object, within: Duration) -> Option<Told> {
        // SAFETY: the message is ours until it is given back below.
        unsafe {
            let message = (self.gst_bus_timed_pop)(bus, within.as_nanos() as u64);
            if message.is_null() {
                return None;
            }
            let told = match (*message).kind {
                EOS => Told::Ended,
                ASYNC_DONE => Told::Arrived,
                ERROR => {
                    let (mut error, mut details) = (null_mut(), null_mut());
                    (self.gst_message_parse_error)(message, &mut error, &mut details);
                    if !details.is_null() {
                        let words = CStr::from_ptr(details).to_string_lossy();
                        tracing::debug!(%words, "GStreamer could not play a movie");
                        (self.g_free)(details.cast());
                    }
                    Told::Failed(self.words(error))
                }
                ELEMENT => {
                    let about = (self.gst_message_get_structure)(message);
                    let missing = c"missing-plugin".as_ptr();
                    if !about.is_null() && (self.gst_structure_has_name)(about, missing) != 0 {
                        Told::Missing
                    } else {
                        Told::Other
                    }
                }
                _ => Told::Other,
            };
            (self.gst_mini_object_unref)(message.cast());
            Some(told)
        }
    }

    /// The size of what goes into an element.
    pub fn size_into(&self, element: Object) -> Option<(u32, u32)> {
        // SAFETY: both references are given back.
        unsafe {
            let pad = (self.gst_element_get_static_pad)(element, c"sink".as_ptr());
            if pad.is_null() {
                return None;
            }
            let caps = (self.gst_pad_get_current_caps)(pad);
            (self.gst_object_unref)(pad);
            if caps.is_null() {
                return None;
            }
            let size = self.size_of(caps);
            (self.gst_mini_object_unref)(caps);
            size
        }
    }

    /// SAFETY: `caps` have to be alive.
    unsafe fn size_of(&self, caps: Object) -> Option<(u32, u32)> {
        let side = |name: &CStr| {
            let mut side = 0;
            // SAFETY: the structure is a part of the caps.
            let known = unsafe {
                let about = (self.gst_caps_get_structure)(caps, 0);
                !about.is_null()
                    && (self.gst_structure_get_int)(about, name.as_ptr(), &mut side) != 0
            };
            u32::try_from(side).ok().filter(|side| known && *side > 0)
        };
        Some((side(c"width")?, side(c"height")?))
    }

    /// The next picture of an `appsink`: `playing` as they come, or else the
    /// one it stopped at.
    pub fn pull(&self, sink: Object, playing: bool, within: Duration) -> Option<crate::Picture> {
        let pull = if playing {
            self.gst_app_sink_try_pull_sample
        } else {
            self.gst_app_sink_try_pull_preroll
        };
        // SAFETY: the sample is ours until it is given back, and its caps and
        // its buffer with it.
        unsafe {
            let sample = pull(sink, within.as_nanos() as u64);
            if sample.is_null() {
                return None;
            }
            let picture = self.copy(sample);
            (self.gst_mini_object_unref)(sample);
            picture
        }
    }

    /// SAFETY: `sample` has to be alive.
    unsafe fn copy(&self, sample: Object) -> Option<crate::Picture> {
        unsafe {
            let caps = (self.gst_sample_get_caps)(sample);
            let buffer = (self.gst_sample_get_buffer)(sample);
            if caps.is_null() || buffer.is_null() {
                return None;
            }
            let (width, height) = self.size_of(caps)?;
            let length = width as usize * height as usize * 4;
            if (self.gst_buffer_get_size)(buffer) != length {
                return None;
            }
            let mut pixels = vec![0; length];
            let copied = (self.gst_buffer_extract)(buffer, 0, pixels.as_mut_ptr().cast(), length);
            (copied == length).then_some(crate::Picture {
                width,
                height,
                pixels,
            })
        }
    }
}
