//! Conformance checks of the upload of a context, third security pass (story a-dispatch-uploads-its-context): the one
//! walk lock of the process (`context_upload::walks`) that every write of an upload and every removal under
//! `contexts/` takes.

use super::context_upload::{Opts, Rig, Tar, TOKEN};
use runbook::context_upload::walks;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn small() -> Vec<u8> {
    Tar::new().file("a", b"a").end()
}

/// A panic while the walk lock is held does not refuse every later upload: the lock is read through its poison.
#[test]
fn an_upload_after_a_panic_under_the_walk_lock_is_kept() {
    let r = Rig::new("cus3-poison", Opts::default());
    let panicked = std::thread::spawn(|| {
        let _walk = walks();
        panic!("a panic while the walk lock is held");
    })
    .join();
    assert!(panicked.is_err());
    let id = r.d().upload_context(&small()).expect("an upload after the panic is kept");
    assert_eq!(r.contexts(), vec![id]);
}

/// `cancel-run` of a run that took an upload removes it under the walk lock (`Daemon::remove_upload`), and the route
/// runs the command on a worker of the HTTP server (`api::command_route`: only `delegate` goes off the workers). While
/// a write of an upload or a sweep holds the lock, as many such cancels as there are workers leave none to answer
/// anything else: a view waits for the walk to end. The lock is held here by the test, in the place of a long write.
#[test]
fn a_view_answers_while_cancels_wait_for_the_walk_lock() {
    let r = Rig::new("cus3-workers", Opts { http: true, ..Opts::default() });
    let auth = format!("Bearer {TOKEN}");
    // the rig's server has two workers: two runs, each waiting on its serial key with an upload it took
    let mut runs = Vec::new();
    let mut holders = Vec::new();
    for key in ["k1", "k2"] {
        let id = r.d().upload_context(&small()).unwrap();
        let (first, second) = r.held(key, &id);
        holders.push(first);
        runs.push(second);
    }
    let walk = walks();
    let cancels: Vec<_> = runs
        .iter()
        .map(|run| {
            let (r_post, auth, body) = (r_addr_post(&r), auth.clone(), format!("{{\"run_id\":\"{run}\"}}"));
            std::thread::spawn(move || r_post(&auth, body.as_bytes()))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let (tx, rx) = mpsc::channel();
    let view = {
        let (get, auth) = (r_addr_get(&r), auth.clone());
        std::thread::spawn(move || {
            let started = Instant::now();
            let status = get(&auth);
            let _ = tx.send((status, started.elapsed()));
        })
    };
    let answered = rx.recv_timeout(Duration::from_secs(2));
    drop(walk);
    let cancelled: Vec<u16> = cancels.into_iter().map(|c| c.join().unwrap()).collect();
    view.join().unwrap();
    for run in holders {
        r.d().cancel_run(runbook::commands::CancelRun { run_id: run }).unwrap();
    }
    assert!(answered.is_ok(), "GET /daemon/views/runs got no answer within 2 s while two cancels waited for the walk lock");
    assert_eq!(cancelled, vec![202, 202], "both cancels are accepted once the walk ends");
}

type Post = Box<dyn Fn(&str, &[u8]) -> u16 + Send>;
type Get = Box<dyn Fn(&str) -> u16 + Send>;

fn r_addr_post(r: &Rig) -> Post {
    let addr = r.addr();
    Box::new(move |auth: &str, body: &[u8]| {
        super::http::send(addr, "POST", "/daemon/commands/cancel-run", &[("Authorization", auth), ("Content-Type", "application/json")], Some(body)).status
    })
}

fn r_addr_get(r: &Rig) -> Get {
    let addr = r.addr();
    Box::new(move |auth: &str| super::http::try_send(addr, "GET", "/daemon/views/runs", &[("Authorization", auth)], None).map_or(0, |resp| resp.status))
}
