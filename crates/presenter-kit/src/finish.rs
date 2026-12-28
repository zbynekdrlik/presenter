//! Work that must not stop in the middle.

use std::future::Future;

use tracing::Instrument;

/// `work` is done whole also when nobody waits for it any more: a page that
/// leaves takes its request along, at whatever `.await` it stands.
///
/// # Errors
/// What `work` says, or that it ended with a panic.
pub async fn to_the_end<T>(
    work: impl Future<Output = anyhow::Result<T>> + Send + 'static,
) -> anyhow::Result<T>
where
    T: Send + 'static,
{
    tokio::spawn(work.in_current_span()).await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn the_work_goes_on_when_the_one_who_asked_has_left() {
        let (started, begun) = oneshot::channel();
        let (done, seen) = oneshot::channel();
        let work = async move {
            let _ = started.send(());
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = done.send(7);
            Ok(())
        };
        tokio::select! {
            _ = to_the_end(work) => panic!("it did not wait for the work"),
            _ = begun => {}
        }
        assert_eq!(seen.await, Ok(7));
    }

    #[tokio::test]
    async fn its_answer_and_its_failure_come_back() {
        assert_eq!(to_the_end(async { Ok(3) }).await.unwrap(), 3);
        let failed = to_the_end::<()>(async { anyhow::bail!("nie") }).await;
        assert_eq!(failed.unwrap_err().to_string(), "nie");
    }
}
