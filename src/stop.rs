//! A switch that ends work under way.
use tokio::sync::watch;

pub struct Switch(watch::Sender<bool>);

#[derive(Clone)]
pub struct Stop(watch::Receiver<bool>);

pub fn switch() -> (Switch, Stop) {
    let (tx, rx) = watch::channel(false);
    (Switch(tx), Stop(rx))
}

impl Switch {
    pub fn stop(&self) {
        let _ = self.0.send(true);
    }
}

impl Stop {
    /// Resolves when the switch is thrown, and never if it no longer can be.
    pub async fn wait(&self) {
        let mut rx = self.0.clone();
        if rx.wait_for(|on| *on).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// `None` when the switch came first. The work is dropped then.
    pub async fn or<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            () = self.wait() => None,
            out = work => Some(out),
        }
    }
}
