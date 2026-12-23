//! `xx-hotkey-v1.xml` (wayland-protocols' experimental directory) and
//! `input-method-unstable-v2.xml` (wayland-protocols-misc), as vendored by
//! Hex at f813fc6a. Both MIT: see each file's copyright header.

macro_rules! client {
    ($name:ident, $path:literal $(, $($import:ident)::+)?) => {
        #[allow(
            dead_code,
            non_camel_case_types,
            non_upper_case_globals,
            non_snake_case,
            unused_imports,
            unused_variables,
            clippy::all
        )]
        pub mod $name {
            // The generated code reaches this through `super::wayland_client`.
            use wayland_client;
            use wayland_client::protocol::*;
            $(use $($import)::+::*;)?

            pub mod __interfaces {
                use wayland_client::protocol::__interfaces::*;
                $(use $($import)::+::__interfaces::*;)?
                wayland_scanner::generate_interfaces!($path);
            }
            use self::__interfaces::*;

            wayland_scanner::generate_client_code!($path);
        }
    };
}

client!(hotkey, "protocols/xx-hotkey-v1.xml");
client!(
    input_method,
    "protocols/input-method-unstable-v2.xml",
    wayland_protocols::wp::text_input::zv3::client
);
