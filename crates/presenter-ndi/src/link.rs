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
        (!receiver.is_null()).then_some(Self { sdk, receiver })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// What a test's library was asked. The receiver it gives points here.
    #[derive(Default)]
    struct Asked {
        connected_after: u32,
        questions: AtomicU32,
        destroyed: AtomicU32,
    }

    /// The name of the source is the address of the test's `Asked`: the library
    /// has no other place to keep something for one test.
    unsafe extern "C" fn create(settings: *const NDIlib_recv_create_v3_t) -> *mut c_void {
        let settings = &*settings;
        assert_eq!(settings.bandwidth, BANDWIDTH_AUDIO_ONLY);
        assert!(settings.source_to_connect_to.p_url_address.is_null());
        let name = CStr::from_ptr(settings.source_to_connect_to.p_ndi_name);
        name.to_str().unwrap().parse::<usize>().unwrap() as *mut c_void
    }

    unsafe extern "C" fn connections(receiver: *mut c_void) -> i32 {
        let asked = &*receiver.cast::<Asked>();
        i32::from(asked.questions.fetch_add(1, Ordering::SeqCst) >= asked.connected_after)
    }

    unsafe extern "C" fn destroy(receiver: *mut c_void) {
        let asked = &*receiver.cast::<Asked>();
        asked.destroyed.fetch_add(1, Ordering::SeqCst);
    }

    /// Whether a source is reached that is connected after so many questions,
    /// and how often its receiver was destroyed.
    async fn asked(connected_after: u32) -> (bool, u32) {
        let asked: &'static Asked = Box::leak(Box::new(Asked {
            connected_after,
            ..Asked::default()
        }));
        let sdk = Arc::new(NdiLib::for_test(create, connections, destroy));
        let name = (std::ptr::from_ref(asked) as usize).to_string();
        let reached = reaches(&sdk, &name).await;
        while Arc::strong_count(&sdk) > 1 {
            tokio::task::yield_now().await;
        }
        (reached, asked.destroyed.load(Ordering::SeqCst))
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_is_reached_as_soon_as_there_is_a_connection() {
        let begun = tokio::time::Instant::now();
        assert_eq!(asked(3).await, (true, 1));
        assert!(begun.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_nobody_answers_for_is_given_up() {
        let begun = tokio::time::Instant::now();
        assert_eq!(asked(u32::MAX).await, (false, 1));
        assert!(begun.elapsed() >= PATIENCE && begun.elapsed() < PATIENCE * 2);
    }

    #[tokio::test]
    async fn a_name_with_a_zero_in_it_is_nobody() {
        let sdk = Arc::new(NdiLib::for_test(create, connections, destroy));
        assert!(!reaches(&sdk, "PC (a\0b)").await);
    }
}
