use anyhow::{Context, Result};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::PathBuf;
use tracing::{debug, info};

// ---------------------------------------------------------------------------
// FFI types
// ---------------------------------------------------------------------------

#[repr(C)]
pub(crate) struct NDIlib_find_create_t {
    pub show_local_sources: bool,
    pub p_groups: *const c_char,
    pub p_extra_ips: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct NDIlib_source_t {
    pub p_ndi_name: *const c_char,
    pub p_url_address: *const c_char,
}

#[repr(C)]
pub(crate) struct NDIlib_recv_create_v3_t {
    pub source_to_connect_to: NDIlib_source_t,
    pub color_format: c_int,
    pub bandwidth: c_int,
    pub allow_video_fields: bool,
    pub p_ndi_recv_name: *const c_char,
}

// ---------------------------------------------------------------------------
// Function pointer types
// ---------------------------------------------------------------------------

type NDIlib_initialize_fn = unsafe extern "C" fn() -> bool;
type NDIlib_destroy_fn = unsafe extern "C" fn();
type NDIlib_find_create_v2_fn =
    unsafe extern "C" fn(p_create_settings: *const NDIlib_find_create_t) -> *mut c_void;
type NDIlib_find_destroy_fn = unsafe extern "C" fn(p_instance: *mut c_void);
type NDIlib_find_wait_for_sources_fn =
    unsafe extern "C" fn(p_instance: *mut c_void, timeout_in_ms: u32) -> bool;
type NDIlib_find_get_current_sources_fn =
    unsafe extern "C" fn(p_instance: *mut c_void, p_no_sources: *mut u32) -> *const NDIlib_source_t;
type NDIlib_recv_create_v3_fn =
    unsafe extern "C" fn(p_create_settings: *const NDIlib_recv_create_v3_t) -> *mut c_void;
type NDIlib_recv_get_no_connections_fn = unsafe extern "C" fn(p_instance: *mut c_void) -> c_int;
type NDIlib_recv_destroy_fn = unsafe extern "C" fn(p_instance: *mut c_void);
// ---------------------------------------------------------------------------
// NdiLib — loaded NDI runtime
// ---------------------------------------------------------------------------

pub struct NdiLib {
    _library: Library,
    pub(crate) initialize: NDIlib_initialize_fn,
    pub(crate) destroy: NDIlib_destroy_fn,
    pub(crate) find_create_v2: NDIlib_find_create_v2_fn,
    pub(crate) find_destroy: NDIlib_find_destroy_fn,
    pub(crate) find_wait_for_sources: NDIlib_find_wait_for_sources_fn,
    pub(crate) find_get_current_sources: NDIlib_find_get_current_sources_fn,
    pub(crate) recv_create_v3: NDIlib_recv_create_v3_fn,
    pub(crate) recv_get_no_connections: NDIlib_recv_get_no_connections_fn,
    pub(crate) recv_destroy: NDIlib_recv_destroy_fn,
}

// NDI library handle is thread-safe — the SDK itself is designed for
// concurrent use from multiple threads.
unsafe impl Send for NdiLib {}
unsafe impl Sync for NdiLib {}

/// Where the library is looked for: in the named folder and nowhere else, or by its name alone when no
/// folder is named. It is the order of gst-plugin-ndi (`ndisys.rs`), so finding the sources and
/// receiving a picture never run on two different libraries, and a missing file of ours does not
/// bring back the closed one, which would also use the Dante network.
fn library_paths(folder: Option<PathBuf>) -> [PathBuf; 2] {
    let folder = folder.unwrap_or_default();
    ["libndi.so.6", "libndi.so.5"].map(|name| folder.join(name))
}

impl NdiLib {
    /// Loads the library the video plugin (gst-plugin-ndi) loads too.
    pub fn load() -> Result<Self> {
        let folder = std::env::var_os("NDI_RUNTIME_DIR_V6");
        Self::load_first(&library_paths(folder.map(PathBuf::from)))
    }

    fn load_first(paths: &[PathBuf]) -> Result<Self> {
        let mut why = Vec::new();
        for path in paths {
            match unsafe { Library::new(path) } {
                Ok(lib) => {
                    info!("loaded NDI library from {}", path.display());
                    return Self::init_from_library(lib);
                }
                Err(e) => why.push(e.to_string()),
            }
        }
        anyhow::bail!("{}", why.join("; "))
    }

    /// A library whose receivers a test plays, and which finds nothing.
    #[cfg(test)]
    pub(crate) fn for_test(
        recv_create_v3: NDIlib_recv_create_v3_fn,
        recv_get_no_connections: NDIlib_recv_get_no_connections_fn,
        recv_destroy: NDIlib_recv_destroy_fn,
    ) -> Self {
        unsafe extern "C" fn yes() -> bool {
            true
        }
        unsafe extern "C" fn nothing() {}
        unsafe extern "C" fn no_finder(_: *const NDIlib_find_create_t) -> *mut c_void {
            std::ptr::null_mut()
        }
        unsafe extern "C" fn end(_: *mut c_void) {}
        unsafe extern "C" fn no_news(_: *mut c_void, _: u32) -> bool {
            false
        }
        unsafe extern "C" fn no_sources(_: *mut c_void, _: *mut u32) -> *const NDIlib_source_t {
            std::ptr::null()
        }
        Self {
            _library: libloading::os::unix::Library::this().into(),
            initialize: yes,
            destroy: nothing,
            find_create_v2: no_finder,
            find_destroy: end,
            find_wait_for_sources: no_news,
            find_get_current_sources: no_sources,
            recv_create_v3,
            recv_get_no_connections,
            recv_destroy,
        }
    }

    // ------------------------------------------------------------------
    // Symbol resolution + initialisation
    // ------------------------------------------------------------------

    fn init_from_library(lib: Library) -> Result<Self> {
        unsafe {
            let initialize: Symbol<NDIlib_initialize_fn> = lib
                .get(b"NDIlib_initialize\0")
                .context("symbol NDIlib_initialize")?;
            let destroy: Symbol<NDIlib_destroy_fn> = lib
                .get(b"NDIlib_destroy\0")
                .context("symbol NDIlib_destroy")?;
            let find_create_v2: Symbol<NDIlib_find_create_v2_fn> = lib
                .get(b"NDIlib_find_create_v2\0")
                .context("symbol NDIlib_find_create_v2")?;
            let find_destroy: Symbol<NDIlib_find_destroy_fn> = lib
                .get(b"NDIlib_find_destroy\0")
                .context("symbol NDIlib_find_destroy")?;
            let find_wait_for_sources: Symbol<NDIlib_find_wait_for_sources_fn> = lib
                .get(b"NDIlib_find_wait_for_sources\0")
                .context("symbol NDIlib_find_wait_for_sources")?;
            let find_get_current_sources: Symbol<NDIlib_find_get_current_sources_fn> = lib
                .get(b"NDIlib_find_get_current_sources\0")
                .context("symbol NDIlib_find_get_current_sources")?;
            let recv_create_v3: Symbol<NDIlib_recv_create_v3_fn> = lib
                .get(b"NDIlib_recv_create_v3\0")
                .context("symbol NDIlib_recv_create_v3")?;
            let recv_get_no_connections: Symbol<NDIlib_recv_get_no_connections_fn> = lib
                .get(b"NDIlib_recv_get_no_connections\0")
                .context("symbol NDIlib_recv_get_no_connections")?;
            let recv_destroy: Symbol<NDIlib_recv_destroy_fn> = lib
                .get(b"NDIlib_recv_destroy\0")
                .context("symbol NDIlib_recv_destroy")?;

            let ndi = Self {
                initialize: *initialize,
                destroy: *destroy,
                find_create_v2: *find_create_v2,
                find_destroy: *find_destroy,
                find_wait_for_sources: *find_wait_for_sources,
                find_get_current_sources: *find_get_current_sources,
                recv_create_v3: *recv_create_v3,
                recv_get_no_connections: *recv_get_no_connections,
                recv_destroy: *recv_destroy,
                _library: lib,
            };

            let ok = (ndi.initialize)();
            if !ok {
                anyhow::bail!("NDIlib_initialize returned false");
            }
            info!("NDI SDK initialised");

            Ok(ndi)
        }
    }
}

impl Drop for NdiLib {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)();
        }
        debug!("NDI SDK destroyed");
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Convert a C string pointer to an owned Rust `String`.
///
/// # Safety
///
/// The caller must ensure `ptr` points to a valid null-terminated C string
/// that remains alive for the duration of this call.
pub(crate) unsafe fn cstr_to_string(ptr: *const c_char) -> Result<String> {
    if ptr.is_null() {
        anyhow::bail!("null C string pointer");
    }
    let cstr = CStr::from_ptr(ptr);
    Ok(cstr
        .to_str()
        .context("invalid UTF-8 in C string")?
        .to_owned())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_folder_is_the_only_place_the_library_comes_from() {
        assert_eq!(
            library_paths(Some("/usr/lib/nstack".into())),
            ["/usr/lib/nstack/libndi.so.6", "/usr/lib/nstack/libndi.so.5"].map(PathBuf::from)
        );
        assert_eq!(
            library_paths(None),
            ["libndi.so.6", "libndi.so.5"].map(PathBuf::from)
        );
    }

    #[test]
    fn a_library_that_does_not_load_says_which_file_and_why() {
        let folder = std::env::temp_dir().join(format!("presenter-ndi-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("libndi.so.6"), [b'x'; 4096]).unwrap();

        let loaded = NdiLib::load_first(&library_paths(Some(folder.clone())));

        std::fs::remove_dir_all(&folder).unwrap();
        let why = loaded.err().expect("no library was there").to_string();
        assert!(why.contains("libndi.so.6: invalid ELF header"), "{why}");
        assert!(
            why.contains("libndi.so.5: cannot open shared object file"),
            "{why}"
        );
    }
}
