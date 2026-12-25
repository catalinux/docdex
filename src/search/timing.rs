use std::cell::RefCell;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::OnceLock;
use std::time::Instant;

type Timings = BTreeMap<&'static str, u64>;

tokio::task_local! {
    static TIMINGS: RefCell<Timings>;
}

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("DOCDEX_SEARCH_TIMINGS").as_deref() == Ok("1"))
}

pub(crate) async fn collect<T>(request: impl Future<Output = T>) -> (T, Timings) {
    TIMINGS
        .scope(RefCell::default(), async {
            let result = request.await;
            (result, TIMINGS.with(RefCell::take))
        })
        .await
}

pub(crate) struct Phase {
    name: &'static str,
    start: Option<Instant>,
}

pub(crate) fn phase(name: &'static str) -> Phase {
    Phase {
        name,
        start: TIMINGS.try_with(|_| Instant::now()).ok(),
    }
}

impl Drop for Phase {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let elapsed = start.elapsed().as_micros() as u64;
            let _ = TIMINGS.try_with(|timings| {
                *timings.borrow_mut().entry(self.name).or_default() += elapsed;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_reports_keep_their_own_phases() {
        let (((), first), ((), second)) = tokio::join!(
            collect(async {
                let _phase = phase("first");
                tokio::task::yield_now().await;
                drop(phase("nested"));
            }),
            collect(async {
                let _phase = phase("second");
                tokio::task::yield_now().await;
            }),
        );
        assert_eq!(
            first.keys().copied().collect::<Vec<_>>(),
            ["first", "nested"]
        );
        assert_eq!(second.keys().copied().collect::<Vec<_>>(), ["second"]);
        assert!(phase("disabled").start.is_none());
    }
}
