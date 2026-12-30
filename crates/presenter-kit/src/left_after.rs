//! A page that leaves in the middle of its request, for tests.

use std::future::{poll_fn, Future};
use std::pin::pin;
use std::task::Poll;

/// `work` until it has waited `times` times, then the one who asked is gone: what
/// is left of `work` is dropped, as Axum drops the handler of a page that has left.
/// `None` when it was not finished by then.
pub async fn left_after<T>(times: usize, work: impl Future<Output = T>) -> Option<T> {
    let (mut work, mut waited) = (pin!(work), 0);
    let until_then = poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(answer) => Poll::Ready(Some(answer)),
        Poll::Pending if waited == times => Poll::Ready(None),
        Poll::Pending => {
            waited += 1;
            Poll::Pending
        }
    });
    until_then.await
}
