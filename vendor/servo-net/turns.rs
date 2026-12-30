/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 70: few connections to a server that speaks HTTP/2.
//!
//! hyper opens a connection for each request that finds none in its pool. A page that asks for a
//! hundred files at once so began a hundred, and dropped nearly all when the first of them could
//! carry everything. Each costs the server and this computer a TLS handshake. Here only the first
//! few begin. The others wait until it is known what the server speaks. With HTTP/2, hyper lets
//! them go as soon as one connection is ready.

use std::collections::HashMap;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use futures::Future;
use futures::future::poll_fn;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio::task;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// How many begin at once. A single connection is slow at first: with one, half of GitHub's
/// scripts took 500 ms instead of 110. With four, its page is ready as early as with a hundred.
const FIRST: usize = 4;
/// How long to wait for somebody else's connection. Then each goes by itself, as before.
const PATIENCE: Duration = Duration::from_secs(5);
/// A connection that is open is in hyper's pool a moment later.
const SETTLED: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Opening,
    Http2,
    /// It carries one request at a time, so everybody needs one.
    Http1,
    Failed,
}

enum Server {
    /// Some are opening a connection. The others hear how that ended.
    Opening {
        outcome: Arc<watch::Sender<Outcome>>,
        begun: usize,
        running: usize,
    },
    Http1,
    /// A connection was opened then. When it has ended, there are first ones again.
    Http2(Instant),
}

/// Who may open connections. Each client has one of its own, as it has a pool of its own.
#[derive(Clone, Default)]
pub struct Turns(Arc<Mutex<HashMap<String, Server>>>);

/// One of those who open the first connections.
pub struct Turn {
    turns: Turns,
    host: String,
    outcome: Arc<watch::Sender<Outcome>>,
    /// Dropped before that, it has failed.
    result: Outcome,
}

impl Turn {
    pub fn done(mut self, http2: bool) {
        self.result = if http2 {
            Outcome::Http2
        } else {
            Outcome::Http1
        };
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut servers = self.turns.0.lock();
        let Some(server) = servers.get_mut(&self.host) else {
            return;
        };
        match server {
            Server::Opening {
                outcome, running, ..
            } if Arc::ptr_eq(outcome, &self.outcome) => {
                *running -= 1;
                if self.result == Outcome::Failed && *running > 0 {
                    return;
                }
            },
            // Another one was faster.
            _ => return,
        }
        match self.result {
            Outcome::Http1 => *server = Server::Http1,
            Outcome::Http2 => *server = Server::Http2(Instant::now()),
            _ => {
                servers.remove(&self.host);
            },
        }
        self.outcome.send_replace(self.result);
    }
}

/// Waits for something as long as anybody wants the connection. hyper lets a request go when
/// another connection can carry it, and finishes the one that it has begun in a task of its own.
async fn while_wanted<F: Future>(own: Option<task::Id>, future: F) -> Result<F::Output, BoxError> {
    let mut future = pin!(future);
    poll_fn(|cx| {
        if task::try_id() != own {
            return Poll::Ready(Err("another connection carries this request".into()));
        }
        future.as_mut().poll(cx).map(Ok)
    })
    .await
}

impl Turns {
    /// `Ok` with a turn for one of the first, or without one if everybody may go. Otherwise what
    /// to wait for.
    fn ask(&self, host: &str) -> Result<Option<Turn>, Result<watch::Receiver<Outcome>, Duration>> {
        let turn = |outcome: &Arc<watch::Sender<Outcome>>| {
            Ok(Some(Turn {
                turns: self.clone(),
                host: host.to_owned(),
                outcome: outcome.clone(),
                result: Outcome::Failed,
            }))
        };
        let mut servers = self.0.lock();
        match servers.get_mut(host) {
            Some(Server::Http1) => Ok(None),
            Some(Server::Opening {
                outcome,
                begun,
                running,
            }) => {
                if *begun == FIRST {
                    return Err(Ok(outcome.subscribe()));
                }
                *begun += 1;
                *running += 1;
                turn(outcome)
            },
            Some(Server::Http2(at)) if at.elapsed() < SETTLED => {
                Err(Err(SETTLED.saturating_sub(at.elapsed())))
            },
            _ => {
                let outcome = Arc::new(watch::channel(Outcome::Opening).0);
                let server = Server::Opening {
                    outcome: outcome.clone(),
                    begun: 1,
                    running: 1,
                };
                servers.insert(host.to_owned(), server);
                turn(&outcome)
            },
        }
    }

    /// Waits until a connection to `host` may be opened. The first ones get a [`Turn`], and say
    /// with it how that went.
    pub async fn wait(&self, host: String) -> Result<Option<Turn>, BoxError> {
        let own = task::try_id();
        loop {
            let mut opening = match self.ask(&host) {
                Ok(turn) => return Ok(turn),
                Err(Ok(opening)) => opening,
                Err(Err(settles)) => {
                    while_wanted(own, tokio::time::sleep(settles)).await?;
                    continue;
                },
            };
            let end = async {
                let ended = opening.wait_for(|outcome| *outcome != Outcome::Opening);
                ended.await.map_or(Outcome::Failed, |outcome| *outcome)
            };
            match while_wanted(own, tokio::time::timeout(PATIENCE, end)).await? {
                Ok(Outcome::Http2) => {},
                // After a failure all try at once. One after the other could take minutes.
                _ => return Ok(None),
            }
        }
    }
}
