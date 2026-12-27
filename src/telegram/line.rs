//! Posts are uploaded side by side and published one after another.
use std::sync::Arc;
use tokio::sync::{Semaphore, oneshot};

/// Posts that upload at the same time.
const UPLOADS: usize = 2;

pub struct Line {
    last: Option<oneshot::Receiver<()>>,
    slots: Arc<Semaphore>,
}

impl Default for Line {
    fn default() -> Self {
        Line {
            last: None,
            slots: Arc::new(Semaphore::new(UPLOADS)),
        }
    }
}

/// A place in the line. Dropping it lets the next one go, but never before
/// everyone ahead has gone.
pub struct Place {
    ahead: Option<oneshot::Receiver<()>>,
    done: Option<oneshot::Sender<()>>,
    slots: Arc<Semaphore>,
}

impl Line {
    pub fn join(&mut self) -> Place {
        let (done, next) = oneshot::channel();
        Place {
            ahead: self.last.replace(next),
            done: Some(done),
            slots: Arc::clone(&self.slots),
        }
    }
}

impl Place {
    /// The work, as soon as few enough others are uploading. The slot is free
    /// again when the work ends, so whoever waits for a turn holds up nobody.
    pub async fn upload<T>(&self, work: impl Future<Output = T>) -> T {
        let _slot = self.slots.acquire().await.expect("never closed");
        work.await
    }

    /// Everyone ahead has published or given up.
    pub async fn turn(&mut self) {
        if let Some(ahead) = &mut self.ahead {
            let _ = ahead.await; // an error is a dropped sender: gone as well
            self.ahead = None;
        }
    }

    /// `count` places in a row where this one was. This one is behind them.
    pub fn split(&mut self, count: usize) -> Vec<Place> {
        let mut line = Line {
            last: self.ahead.take(),
            slots: Arc::clone(&self.slots),
        };
        let places = (0..count).map(|_| line.join()).collect();
        self.ahead = line.last;
        places
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let (Some(ahead), Some(done)) = (self.ahead.take(), self.done.take()) else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = ahead.await;
                drop(done);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn the_order_holds_whoever_is_ready_first_or_gives_up() {
        let mut line = Line::default();
        let mut first = line.join();
        let seen = Mutex::new(Vec::new());
        let go = |name: &'static str, mut place: Place, seconds: u64| {
            let seen = &seen;
            async move {
                let work = tokio::time::sleep(Duration::from_secs(seconds));
                place.upload(work).await;
                place.turn().await;
                seen.lock().unwrap().push(name);
            }
        };
        let mut inner = first.split(2).into_iter();
        let (a, b) = (inner.next().unwrap(), inner.next().unwrap());
        drop(line.join()); // gives up at once
        let last = line.join();
        drop(first);
        tokio::join!(go("d", last, 0), go("b", b, 1), go("a", a, 9));
        assert_eq!(*seen.lock().unwrap(), ["a", "b", "d"]);
    }
}
