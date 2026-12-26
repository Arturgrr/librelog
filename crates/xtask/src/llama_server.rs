//! Builds the llama-server the app bundles as `librelog-llama-server`: one
//! statically linked executable from llama.cpp at a pinned commit, with the
//! web UI, RPC, HTTPS and subprocess support left out. On macOS it embeds the
//! Metal shaders; on Linux x86-64 it carries the Vulkan backend, links only
//! glibc and the system's Vulkan loader, and runs on the CPU when no Vulkan
//! GPU is usable. On Windows x86-64 it carries the Vulkan backend too, with
//! the C runtime linked in, so it needs only system DLLs; `vulkan-1.dll`, which
//! GPU drivers install, is loaded on first use, so the server also starts on
//! the CPU where it is missing.

use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use xshell::{Shell, cmd};

const REPOSITORY: &str = "https://github.com/ggml-org/llama.cpp";
/// llama.cpp v0.9.0.
const TAG: &str = "b12110";
const COMMIT: &str = "cd959bae99ff4bed22bef2604f45241c09bbb8c8";

/// Built-in models ship for Apple silicon outside the App Store and for Linux
/// and Windows on x86-64.
fn configure(triple: &str) -> Option<&'static [&'static str]> {
    match triple {
        "aarch64-apple-darwin" => Some(MACOS_CONFIGURE),
        "x86_64-unknown-linux-gnu" => Some(LINUX_X86_64_CONFIGURE),
        "x86_64-pc-windows-msvc" => Some(WINDOWS_X86_64_CONFIGURE),
        _ => None,
    }
}

const MACOS_CONFIGURE: &[&str] = &[
    "-DCMAKE_BUILD_TYPE=Release",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DLLAMA_BUILD_SERVER=ON",
    "-DLLAMA_BUILD_TOOLS=ON",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    "-DLLAMA_BUILD_APP=OFF",
    "-DGGML_METAL_EMBED_LIBRARY=ON",
    // The build machine's CPU features would crash older Apple silicon.
    "-DGGML_NATIVE=OFF",
    "-DGGML_RPC=OFF",
    "-DLLAMA_CONNECT=OFF",
    "-DLLAMA_OPENSSL=OFF",
    "-DLLAMA_BUILD_UI=OFF",
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    // Without subprocess support the server cannot run tools at all.
    "-DLLAMA_SUBPROCESS=OFF",
    "-DCMAKE_OSX_DEPLOYMENT_TARGET=15.0",
    "-DCMAKE_OSX_ARCHITECTURES=arm64",
];

const LINUX_X86_64_CONFIGURE: &[&str] = &[
    "-DCMAKE_BUILD_TYPE=Release",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DLLAMA_BUILD_SERVER=ON",
    "-DLLAMA_BUILD_TOOLS=ON",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    "-DLLAMA_BUILD_APP=OFF",
    "-DGGML_VULKAN=ON",
    // AVX2, FMA, F16C and BMI2, the floor transcription already requires;
    // the plugin refuses CPUs below it instead of crashing.
    "-DGGML_NATIVE=OFF",
    // ggml's own thread pool, so libgomp need not be installed.
    "-DGGML_OPENMP=OFF",
    "-DGGML_RPC=OFF",
    "-DLLAMA_CONNECT=OFF",
    "-DLLAMA_OPENSSL=OFF",
    "-DLLAMA_BUILD_UI=OFF",
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    "-DLLAMA_SUBPROCESS=OFF",
    "-DCMAKE_EXE_LINKER_FLAGS=-static-libstdc++ -static-libgcc -s",
];

const WINDOWS_X86_64_CONFIGURE: &[&str] = &[
    "-DCMAKE_BUILD_TYPE=Release",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DLLAMA_BUILD_SERVER=ON",
    "-DLLAMA_BUILD_TOOLS=ON",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    "-DLLAMA_BUILD_APP=OFF",
    "-DGGML_VULKAN=ON",
    // The same AVX2 floor as Linux; the plugin checks the CPU first.
    "-DGGML_NATIVE=OFF",
    "-DGGML_AVX2=ON",
    "-DGGML_FMA=ON",
    "-DGGML_F16C=ON",
    "-DGGML_OPENMP=OFF",
    "-DGGML_RPC=OFF",
    "-DLLAMA_CONNECT=OFF",
    "-DLLAMA_OPENSSL=OFF",
    "-DLLAMA_BUILD_UI=OFF",
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    "-DLLAMA_SUBPROCESS=OFF",
    // The static C runtime: no Visual C++ redistributable to install.
    "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded",
    "-DCMAKE_EXE_LINKER_FLAGS=/DELAYLOAD:vulkan-1.dll delayimp.lib",
    // MSBuild's file tracker cannot write its logs under the path of ggml's
    // nested shader generator build (MAX_PATH); Ninja keeps no such logs.
    "-GNinja",
];

/// Where llama.cpp is built. On Windows that is a short path of its own:
/// ggml builds its shader generator in a nested project whose object paths
/// outgrow MAX_PATH from a target directory a few folders deep.
fn build_dir(source: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash, Hasher};
    if cfg!(windows)
        && let Some(base) = env::var_os("LOCALAPPDATA").or_else(|| env::var_os("TEMP"))
    {
        // One per checkout: CMake refuses a build directory of another source.
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        return PathBuf::from(base)
            .join("llb")
            .join(format!("{:08x}", hasher.finish() as u32));
    }
    source.join("build-librelog")
}

/// Puts the MSVC tools and Ninja on `sh`'s PATH, as a Visual Studio x64 prompt
/// does; the Ninja generator, unlike Visual Studio's, does not look for them.
#[cfg(windows)]
fn enter_msvc_environment(sh: &Shell) -> Result<()> {
    use std::os::windows::process::CommandExt;

    if cmd!(sh, "where cl")
        .quiet()
        .ignore_stdout()
        .ignore_stderr()
        .run()
        .is_err()
    {
        let installer = env::var_os("ProgramFiles(x86)")
            .map(PathBuf::from)
            .context("ProgramFiles(x86) is not set")?
            .join("Microsoft Visual Studio/Installer/vswhere.exe");
        let found = cmd!(
            sh,
            "{installer} -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath"
        )
        .read()
        .context("run vswhere to find the Visual Studio C++ tools")?;
        let root = PathBuf::from(found.trim());
        let vcvars = root.join("VC/Auxiliary/Build/vcvars64.bat");
        ensure!(
            vcvars.is_file(),
            "the Visual Studio C++ tools are not installed: {} is missing",
            vcvars.display()
        );
        // cmd.exe reads its own quoting, so the line is passed as it is.
        let output = std::process::Command::new("cmd.exe")
            .raw_arg(format!(
                "/d /s /c \"call \"{}\" >nul && set\"",
                vcvars.display().to_string().replace('/', "\\")
            ))
            .output()
            .context("run vcvars64.bat")?;
        ensure!(output.status.success(), "vcvars64.bat failed");
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some((name, value)) = line.split_once('=')
                && !name.is_empty()
            {
                sh.set_var(name, value);
            }
        }
        // Visual Studio ships a Ninja that vcvars64.bat leaves off the PATH.
        let ninja = root.join("Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja");
        if ninja.is_dir() {
            let mut path = sh.var_os("PATH").unwrap_or_default();
            path.push(";");
            path.push(&ninja);
            sh.set_var("PATH", path);
        }
    }
    // Any GCC or Clang on the PATH would come before cl otherwise, in the
    // nested shader generator build too.
    sh.set_var("CC", "cl");
    sh.set_var("CXX", "cl");
    Ok(())
}

/// The server's file name, as Tauri expects an external binary.
fn executable(triple: &str, name: &str) -> String {
    if triple.contains("windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

pub(crate) fn prepare(
    sh: &Shell,
    triple: &str,
    work_dir: &Path,
    binaries_dir: &Path,
) -> Result<()> {
    let Some(configure) = configure(triple) else {
        println!(
            "prepare-binaries: skipping librelog-llama-server: built-in models do not ship for {triple}"
        );
        return Ok(());
    };

    let source = work_dir.join(format!("llama.cpp-{TAG}"));
    let build = build_dir(&source);
    let dst = binaries_dir.join(executable(
        triple,
        &format!("librelog-llama-server-{triple}"),
    ));
    // Beside the binary, so the pair can be cached without the build directory.
    let stamp = binaries_dir.join(format!(".librelog-llama-server-{triple}.stamp"));
    let expected_stamp = format!("{COMMIT}\n{}\n", configure.join("\n"));
    if dst.is_file() && fs::read_to_string(&stamp).ok().as_deref() == Some(&expected_stamp) {
        println!("prepare-binaries: binaries/librelog-llama-server-{triple} is up to date");
        return Ok(());
    }

    // A CI cache can bring back the directory without a working checkout;
    // git then answers for the repository around it. Start over from a
    // fresh clone whenever the checkout is not the pinned one.
    if source.exists() && checkout_head(sh, &source).as_deref() != Some(COMMIT) {
        fs::remove_dir_all(&source).context("remove a stale llama.cpp checkout")?;
    }
    if !source.exists() {
        fs::create_dir_all(work_dir).context("create llama.cpp work directory")?;
        cmd!(
            sh,
            "git clone --depth 1 --branch {TAG} {REPOSITORY} {source}"
        )
        .run()?;
    }
    let head = checkout_head(sh, &source).unwrap_or_default();
    ensure!(
        head.trim() == COMMIT,
        "llama.cpp {TAG} resolved to {head}, not the pinned {COMMIT}; delete {} and check the tag",
        source.display()
    );

    #[cfg(windows)]
    enter_msvc_environment(sh)?;

    let build_number = TAG.trim_start_matches('b');
    let short_commit = &COMMIT[..8];
    cmd!(
        sh,
        "cmake -S {source} -B {build} {configure...} -DLLAMA_BUILD_NUMBER={build_number} -DLLAMA_BUILD_COMMIT={short_commit}"
    )
    .run()?;
    let jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .to_string();
    cmd!(
        sh,
        "cmake --build {build} --config Release --target llama-server -j {jobs}"
    )
    .run()?;

    let built = build.join("bin").join(executable(triple, "llama-server"));
    ensure!(built.is_file(), "{} was not built", built.display());
    check_system_libraries_only(sh, &built)?;
    fs::create_dir_all(binaries_dir).context("create binaries/")?;
    fs::copy(&built, &dst)
        .with_context(|| format!("copy {} -> {}", built.display(), dst.display()))?;
    fs::write(&stamp, expected_stamp).context("write build stamp")?;
    println!(
        "prepare-binaries: binaries/{}",
        executable(triple, &format!("librelog-llama-server-{triple}"))
    );
    Ok(())
}

/// The app bundles one file, so the server must not load llama.cpp or ggml
/// libraries from next to itself.
/// The commit checked out at `source`, if `source` is itself a git checkout
/// and not a directory inside another repository.
fn checkout_head(sh: &Shell, source: &Path) -> Option<String> {
    let top = cmd!(sh, "git -C {source} rev-parse --show-toplevel")
        .quiet()
        .ignore_stderr()
        .read()
        .ok()?;
    if fs::canonicalize(top.trim()).ok()? != fs::canonicalize(source).ok()? {
        return None;
    }
    cmd!(sh, "git -C {source} rev-parse HEAD")
        .quiet()
        .ignore_stderr()
        .read()
        .ok()
        .map(|head| head.trim().to_string())
}

fn check_system_libraries_only(sh: &Shell, binary: &Path) -> Result<()> {
    if cfg!(target_os = "linux") {
        return check_linux_libraries(sh, binary);
    }
    if cfg!(windows) {
        return check_windows_libraries(sh, binary);
    }
    let linked = cmd!(sh, "otool -L {binary}").read()?;
    let foreign: Vec<&str> = linked
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.starts_with("/usr/lib/") && !line.starts_with("/System/Library/"))
        .collect();
    if !foreign.is_empty() {
        bail!(
            "{} links libraries outside the system: {}",
            binary.display(),
            foreign.join(", ")
        );
    }
    Ok(())
}

/// glibc's own libraries and the Vulkan loader, which the packages depend on
/// (`libvulkan1`, `vulkan-loader`) and an AppImage takes from the system.
const LINUX_SYSTEM_LIBRARIES: &[&str] = &[
    "libc.so.6",
    "libm.so.6",
    "libpthread.so.0",
    "libdl.so.2",
    "librt.so.1",
    "ld-linux-x86-64.so.2",
    "libvulkan.so.1",
];

fn check_linux_libraries(sh: &Shell, binary: &Path) -> Result<()> {
    let dynamic = cmd!(sh, "readelf -d {binary}").read()?;
    let foreign: Vec<&str> = dynamic
        .lines()
        .filter(|line| line.contains("(NEEDED)"))
        .filter_map(|line| {
            line.split_once('[')?
                .1
                .split_once(']')
                .map(|(name, _)| name)
        })
        .filter(|name| !LINUX_SYSTEM_LIBRARIES.contains(name))
        .collect();
    if !foreign.is_empty() {
        bail!(
            "{} links libraries outside glibc and the Vulkan loader: {}",
            binary.display(),
            foreign.join(", ")
        );
    }
    ensure!(
        !dynamic.contains("(RPATH)") && !dynamic.contains("(RUNPATH)"),
        "{} has an RPATH and could load libraries from next to itself",
        binary.display()
    );
    Ok(())
}

/// Windows' own DLLs, which every supported version has. The Vulkan loader,
/// which only GPU drivers install, must be delay-loaded instead.
fn windows_system_library(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("api-ms-win-")
        || [
            "kernel32.dll",
            "advapi32.dll",
            "ws2_32.dll",
            "user32.dll",
            "shell32.dll",
            "ole32.dll",
            "bcrypt.dll",
            "ntdll.dll",
        ]
        .contains(&name.as_str())
}

/// The DLLs a program needs to start and those it loads on first use, from
/// `dumpbin /dependents`.
fn parse_dependents(output: &str) -> (Vec<&str>, Vec<&str>) {
    let mut delayed = false;
    let (mut at_start, mut on_use) = (Vec::new(), Vec::new());
    for line in output.lines().map(str::trim) {
        if line.contains("delay load dependencies") {
            delayed = true;
        } else if line.to_ascii_lowercase().ends_with(".dll") && !line.contains(' ') {
            let list = if delayed { &mut on_use } else { &mut at_start };
            list.push(line);
        }
    }
    (at_start, on_use)
}

fn check_windows_libraries(sh: &Shell, binary: &Path) -> Result<()> {
    let dependents = cmd!(sh, "dumpbin /nologo /dependents {binary}").read()?;
    let (at_start, on_use) = parse_dependents(&dependents);
    let foreign: Vec<&str> = at_start
        .into_iter()
        .filter(|name| !windows_system_library(name))
        .collect();
    if !foreign.is_empty() {
        bail!(
            "{} needs DLLs outside Windows to start: {}",
            binary.display(),
            foreign.join(", ")
        );
    }
    ensure!(
        on_use
            .iter()
            .any(|name| name.eq_ignore_ascii_case("vulkan-1.dll")),
        "{} was built without the Vulkan backend",
        binary.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_gets_an_exe_and_its_own_configuration() {
        assert_eq!(
            executable("x86_64-pc-windows-msvc", "llama-server"),
            "llama-server.exe"
        );
        assert_eq!(
            executable("x86_64-unknown-linux-gnu", "llama-server"),
            "llama-server"
        );
        let windows = configure("x86_64-pc-windows-msvc").unwrap();
        assert!(windows.contains(&"-DGGML_VULKAN=ON"));
        assert!(windows.contains(&"-DLLAMA_SUBPROCESS=OFF"));
        assert!(configure("aarch64-pc-windows-msvc").is_none());
    }

    // The C runtime is linked in and the Vulkan loader loads on first use, so
    // the server starts on a PC without either.
    #[test]
    fn a_dll_the_server_needs_to_start_must_come_with_windows() {
        let (at_start, on_use) = parse_dependents(
            "Dump of file C:\\llb\\bin\\llama-server.exe\r\n\r\n  Image has the following dependencies:\r\n\r\n    KERNEL32.dll\r\n    api-ms-win-core-synch-l1-2-0.dll\r\n    VCRUNTIME140.dll\r\n\r\n  Image has the following delay load dependencies:\r\n\r\n    vulkan-1.dll\r\n",
        );
        assert_eq!(on_use, ["vulkan-1.dll"]);
        let foreign = at_start
            .into_iter()
            .filter(|name| !windows_system_library(name))
            .collect::<Vec<_>>();
        assert_eq!(foreign, ["VCRUNTIME140.dll"]);
        assert!(!windows_system_library("vulkan-1.dll"));
    }
}
