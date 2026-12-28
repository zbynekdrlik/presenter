//! Whether our library reaches a source (#925, #1142).
//!
//! A source that is listed on the network and sends no picture is either silent
//! or out of reach, and the person who has to help needs to know which. Only the
//! library knows: it chooses the address, and it leaves the Dante network alone.
//! So it is asked, by a second receiver of the same name that takes no pictures.

use std::ffi::{c_void, CString};
use std::sync::Arc;
use std::time::Duration;

use crate::ndi_sdk::{NDIlib_recv_create_v3_t, NDIlib_source_t, NdiLib};

/// It tries the addresses of a source one after the other, 2 s each.
const PATIENCE: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);

/// Sound only: then the sender sends no pictures for it. Both libraries know
/// this value; "texts only" (-10) means everything to nstack.
const BANDWIDTH_AUDIO_ONLY: i32 = 10;

/// A receiver that is asked for its connection and for nothing else.
struct Link {
    sdk: Arc<NdiLib>,
    receiver: *mut c_void,
}

// SAFETY: the library's receivers may be asked and destroyed from any thread.
unsafe impl Send for Link {}
unsafe impl Sync for Link {}

impl Link {
    fn to(sdk: &Arc<NdiLib>, ndi_name: &str) -> Option<Self> {
        let name = CString::new(ndi_name).ok()?;
        let settings = NDIlib_recv_create_v3_t {
            source_to_connect_to: NDIlib_source_t {
                p_ndi_name: name.as_ptr(),
                p_url_address: std::ptr::null(),
            },
            color_format: 0,
            bandwidth: BANDWIDTH_AUDIO_ONLY,
            allow_video_fields: true,
            p_ndi_recv_name: std::ptr::null(),
        };
        // SAFETY: the library copies the texts before it returns.
        let receiver = unsafe { (sdk.recv_create_v3)(&settings) };
        let sdk = Arc::clone(sdk);
        (!receiver.is_null()).then(|| Self { sdk, receiver })
    }

    fn is_connected(&self) -> bool {
        // SAFETY: the receiver lives as long as `self`.
        unsafe { (self.sdk.recv_get_no_connections)(self.receiver) > 0 }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // SAFETY: nobody else has the receiver.
        unsafe { (self.sdk.recv_destroy)(self.receiver) };
    }
}

/// Whether the library gets a connection to the source called `ndi_name`.
pub(crate) async fn reaches(sdk: &Arc<NdiLib>, ndi_name: &str) -> bool {
    let Some(link) = Link::to(sdk, ndi_name) else {
        return false;
    };
    let connected = async {
        while !link.is_connected() {
            tokio::time::sleep(STEP).await;
        }
    };
    let reached = tokio::time::timeout(PATIENCE, connected).await.is_ok();
    // The library waits for its thread here.
    tokio::task::spawn_blocking(move || drop(link));
    reached
}

/// A library whose one source a test plays.
#[cfg(test)]
pub(crate) mod played {
    use super::*;
    use std::ffi::CStr;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The source is connected after so many questions; what it was asked is
    /// counted. The receiver that the library gives points here.
    pub(crate) struct Played {
        connected_after: u32,
        asked: AtomicU32,
        destroyed: AtomicU32,
    }

    impl Played {
        pub(crate) fn new(connected_after: u32) -> &'static Self {
            Box::leak(Box::new(Self {
                connected_after,
                asked: AtomicU32::new(0),
                destroyed: AtomicU32::new(0),
            }))
        }

        /// Its name is its place in the memory: the library has no other one to
        /// keep something for a single test.
        pub(crate) fn name(&self) -> String {
            (std::ptr::from_ref(self) as usize).to_string()
        }

        pub(crate) fn library(&self) -> Arc<NdiLib> {
            Arc::new(NdiLib::for_test(create, connections, destroy))
        }

        pub(crate) fn asked(&self) -> u32 {
            self.asked.load(Ordering::SeqCst)
        }

        pub(crate) fn destroyed(&self) -> u32 {
            self.destroyed.load(Ordering::SeqCst)
        }
    }

    /// No receiver for a name that is no place in the memory.
    unsafe extern "C" fn create(settings: *const NDIlib_recv_create_v3_t) -> *mut c_void {
        let settings = &*settings;
        assert_eq!(settings.bandwidth, BANDWIDTH_AUDIO_ONLY);
        assert!(settings.source_to_connect_to.p_url_address.is_null());
        let name = CStr::from_ptr(settings.source_to_connect_to.p_ndi_name);
        name.to_str().unwrap().parse::<usize>().unwrap_or(0) as *mut c_void
    }

    unsafe extern "C" fn connections(receiver: *mut c_void) -> i32 {
        let source = &*receiver.cast::<Played>();
        i32::from(source.asked.fetch_add(1, Ordering::SeqCst) >= source.connected_after)
    }

    unsafe extern "C" fn destroy(receiver: *mut c_void) {
        let source = &*receiver.cast::<Played>();
        source.destroyed.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::played::Played;
    use super::*;

    /// The receiver ends beside the answer, on another thread.
    async fn ended(source: &Played) -> bool {
        for _ in 0..500 {
            if source.destroyed() == 1 {
                return true;
            }
            std::thread::yield_now();
            tokio::task::yield_now().await;
            tokio::task::spawn_blocking(|| ()).await.unwrap();
        }
        false
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_is_reached_as_soon_as_there_is_a_connection() {
        let begun = tokio::time::Instant::now();
        let source = Played::new(3);
        assert!(reaches(&source.library(), &source.name()).await);
        assert!(begun.elapsed() < Duration::from_secs(1));
        assert!(ended(source).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_nobody_answers_for_is_given_up() {
        let begun = tokio::time::Instant::now();
        let source = Played::new(u32::MAX);
        assert!(!reaches(&source.library(), &source.name()).await);
        assert!(begun.elapsed() >= PATIENCE && begun.elapsed() < PATIENCE * 2);
        assert!(ended(source).await);
    }

    /// The page that asked has left.
    #[tokio::test(start_paused = true)]
    async fn a_question_nobody_waits_for_any_more_ends_its_receiver() {
        let source = Played::new(u32::MAX);
        let (sdk, name) = (source.library(), source.name());
        let asked = tokio::time::timeout(Duration::from_secs(1), reaches(&sdk, &name));
        assert!(asked.await.is_err());
        assert_eq!(source.destroyed(), 1);
    }

    #[tokio::test]
    async fn a_name_the_library_takes_no_receiver_for_is_nobody() {
        let sdk = Played::new(0).library();
        assert!(!reaches(&sdk, "PC (a\0b)").await, "a zero in it");
        assert!(!reaches(&sdk, "PC (refused)").await);
    }
}
