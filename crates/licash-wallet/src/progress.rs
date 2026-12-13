//! Short, data-free descriptions of work on behalf of the current caller.

use std::{cell::RefCell, future::Future, rc::Rc};

/// A view's listener. It must not block or call back into the wallet.
pub type Listener = Rc<dyn Fn(&'static str)>;

thread_local! {
    static CURRENT: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// For a foreign caller wrapping a blocking call. Restore on the same thread.
pub fn replace(listener: Option<Listener>) -> Option<Listener> {
    CURRENT.replace(listener)
}

/// Observe a blocking call, restoring the previous listener on return.
pub fn observe<T>(listener: Option<Listener>, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Listener>);
    impl Drop for Restore {
        fn drop(&mut self) {
            replace(self.0.take());
        }
    }
    let _restore = Restore(replace(listener));
    run()
}

/// Observe only polls of this future, never other tasks on the worker.
pub async fn watching<F: Future>(listener: Listener, run: F) -> F::Output {
    let mut run = std::pin::pin!(run);
    std::future::poll_fn(|cx| observe(Some(listener.clone()), || run.as_mut().poll(cx))).await
}

/// The step starting now. No addresses, identifiers or other payment data.
pub fn stage(label: &'static str) {
    if let Some(tell) = CURRENT.with_borrow(Clone::clone) {
        tell(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_calls_and_background_work_stay_apart() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let listen = |id| {
            let seen = seen.clone();
            Rc::new(move |step| seen.borrow_mut().push((id, step))) as Listener
        };
        let run = |label| async move {
            stage(label);
            tokio::task::yield_now().await;
            stage(label);
        };
        tokio::join!(
            watching(listen(1), run("first")),
            watching(listen(2), run("second")),
            run("background")
        );
        stage("after");
        let mut seen = seen.borrow_mut();
        seen.sort();
        assert_eq!(
            *seen,
            [(1, "first"), (1, "first"), (2, "second"), (2, "second")]
        );
    }
}
