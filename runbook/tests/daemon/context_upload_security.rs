//! Conformance checks of the upload of a context against its own contract (story a-dispatch-uploads-its-context,
//! security review): what the unpack must refuse, what it must hold in memory, and how a context id is admitted. The
//! parser cases call `context_upload::plan` on archives built here in memory; the admission cases use the daemon of
//! `context_upload`'s rig on a `SetClock`.

use super::context_upload::{header, seal, Opts, Rig, Tar};
use runbook::context_copy::CopyRules;
use runbook::context_upload::plan;
use std::sync::Arc;

fn code_of(body: &[u8]) -> &'static str {
    match plan(body, &CopyRules::default()) {
        Ok(_) => "taken",
        Err(r) => r.code(),
    }
}

// ---- a symbolic link that leaves the tree through another link of the archive ----

/// `d -> .` makes `d/d` the root itself, so `x -> d/d/..` resolves to the directory above the tree. The walk of the
/// target only asks whether the exact path before a `..` is a link of the archive, and `d/d` is none.
#[test]
fn a_symbolic_link_that_leaves_the_tree_through_a_chain_of_archive_links_is_refused() {
    let body = Tar::new().symlink("d", ".").symlink("x", "d/d/..").end();
    assert_eq!(code_of(&body), "context-entry-refused", "x -> d/d/.. with d -> . resolves above the tree");
    // the same through the route: the stored link points outside contexts/<id>/tree
    let r = Rig::new("cus-chain", Opts::default());
    match r.d().upload_context(&body) {
        Err(refused) => assert_eq!(refused.code(), "context-entry-refused"),
        Ok(id) => {
            let tree = r.upload_dir(&id).join("tree");
            let at = std::fs::canonicalize(tree.join("x")).unwrap();
            panic!("the upload was kept, and its link x resolves to {} outside {}", at.display(), std::fs::canonicalize(&tree).unwrap().display());
        }
    }
}

#[test]
fn a_deeper_chain_of_archive_links_cannot_climb_further() {
    // 8 times d, 7 times ..: lexically inside (at d), really seven directories above the tree
    let target = format!("{}{}", "d/".repeat(8), "../".repeat(7));
    let body = Tar::new().symlink("d", ".").symlink("x", target.trim_end_matches('/')).end();
    assert_eq!(code_of(&body), "context-entry-refused");
}

// ---- memory of the plan ----

fn peak_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).expect("VmHWM in /proc/self/status");
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

/// A path of 2048 one-byte names (4095 bytes, under the 4096 bound) implies 2047 directories; the plan keeps each one's
/// full prefix twice (the map of seen paths and the entry list), so its memory grows with the square of the depth. With
/// the default `copy_max_entries` (50,000) about 24 such paths fit one archive of about 130 KB.
#[test]
fn the_plan_of_one_deep_path_holds_memory_bounded_by_the_body() {
    let deep = vec!["x"; 2048].join("/");
    assert_eq!(deep.len(), 4095);
    let body = Tar::new().entry(deep.as_bytes(), b'0', b"x", 0o644, b"").end();
    let before = peak_kib();
    let planned = plan(&body, &CopyRules::default());
    let after = peak_kib();
    assert!(planned.is_ok(), "the path is within every bound of the contract");
    drop(planned);
    let grown_mib = (after.saturating_sub(before)) / 1024;
    assert!(grown_mib < 64, "a body of {} bytes made the plan's peak memory grow by {grown_mib} MiB", body.len());
}

// ---- the parser's refusals that the suite does not name ----

#[test]
fn a_gnu_long_name_cannot_carry_a_dot_dot_or_absolute_path() {
    for name in [&b"../evil"[..], b"/etc/evil", b"a/../../evil"] {
        let mut data = name.to_vec();
        data.push(0);
        let body = Tar::new().entry(b"././@LongLink", b'L', &data, 0o644, b"").file("harmless", b"x").end();
        assert_eq!(code_of(&body), "context-entry-refused", "{}", String::from_utf8_lossy(name));
    }
}

#[test]
fn a_gnu_long_link_cannot_carry_an_escaping_target() {
    let body = Tar::new().entry(b"././@LongLink", b'K', b"../../x\0", 0o644, b"").symlink("l", "inside").end();
    assert_eq!(code_of(&body), "context-entry-refused");
}

#[test]
fn a_pax_path_overrides_the_header_name_and_is_checked() {
    let body = Tar::new().pax(&[("path", b"/abs")]).file("harmless", b"x").end();
    assert_eq!(code_of(&body), "context-entry-refused");
    let body = Tar::new().pax(&[("linkpath", b"/etc/passwd")]).symlink("l", "inside").end();
    assert_eq!(code_of(&body), "context-entry-refused");
}

#[test]
fn a_global_pax_header_that_renames_every_entry_is_unreadable() {
    let data = b"15 path=/abs/x\n".to_vec();
    let mut tar = Tar::new().file("first", b"x");
    tar = tar.entry(b"g", b'g', &data, 0o644, b"");
    let body = tar.file("second", b"x").end();
    assert_eq!(code_of(&body), "context-archive-unreadable");
}

fn with_size_field(name: &[u8], field: [u8; 12], trailing: usize) -> Vec<u8> {
    let mut h = header(name, b'0', 0, 0o644, b"");
    h[124..136].copy_from_slice(&field);
    seal(&mut h);
    let mut body = Tar::new().file("first", b"x").0;
    body.extend_from_slice(&h);
    body.extend(std::iter::repeat_n(0u8, trailing));
    body
}

#[test]
fn a_base_256_size_that_is_huge_or_negative_is_unreadable() {
    let mut huge = [0xffu8; 12];
    huge[0] = 0x80;
    assert_eq!(code_of(&with_size_field(b"big", huge, 2048)), "context-archive-unreadable");
    let negative = [0xffu8; 12];
    assert_eq!(code_of(&with_size_field(b"neg", negative, 2048)), "context-archive-unreadable");
    // a base-256 size larger than the body
    let mut big = [0u8; 12];
    big[0] = 0x80;
    big[8] = 0x01;
    assert_eq!(code_of(&with_size_field(b"over", big, 2048)), "context-archive-unreadable");
}

#[test]
fn a_later_header_with_a_wrong_checksum_is_unreadable() {
    let mut body = Tar::new().file("first", b"x").0;
    let mut h = header(b"second", b'0', 0, 0o644, b"");
    h[148] ^= 0x01;
    body.extend_from_slice(&h);
    body.extend(std::iter::repeat_n(0u8, 1024));
    assert_eq!(code_of(&body), "context-archive-unreadable");
}

#[test]
fn a_directory_cannot_replace_a_file_nor_a_file_a_directory() {
    assert_eq!(code_of(&Tar::new().file("a", b"x").dir("a").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().dir("a").file("a", b"x").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().file("a/b", b"x").file("a", b"x").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().file("./a", b"x").file("a", b"y").end()), "context-entry-refused");
}

#[test]
fn a_hard_link_to_a_symbolic_link_or_through_one_is_refused() {
    assert_eq!(code_of(&Tar::new().symlink("s", "f").file("f", b"x").hardlink("h", "s").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().dir("d").file("d/f", b"x").symlink("s", "d").hardlink("h", "s/f").end()), "context-entry-refused");
}

#[test]
fn an_extended_header_with_no_entry_after_it_is_unreadable() {
    let body = Tar::new().file("a", b"x").pax(&[("path", b"b")]).end();
    assert_eq!(code_of(&body), "context-archive-unreadable");
}

// ---- the context id ----

#[test]
fn a_context_id_that_is_a_path_or_not_canonical_is_no_such_context() {
    let r = Rig::new("cus-id", Opts::default());
    let id = r.d().upload_context(&Tar::new().file("a", b"x").end()).unwrap();
    for bad in ["../../etc", "..", ".", "", &format!("{id}/../{id}"), &id.to_uppercase(), &format!(".upload-{id}"), &format!("{id}/tree")] {
        let o = r.submit(|s| s.context_id = Some(bad.to_owned())).unwrap();
        assert_eq!(o.name, "no-such-context", "{bad:?}: {o:?}");
    }
    assert!(r.upload_dir(&id).exists(), "a refused id touches no upload");
}

#[test]
fn of_many_submits_racing_for_one_id_exactly_one_takes_it() {
    let r = Arc::new(Rig::new("cus-race", Opts::default()));
    let id = r.d().upload_context(&Tar::new().file("a", b"x").end()).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (r, id) = (r.clone(), id.clone());
            std::thread::spawn(move || r.submit(|s| s.context_id = Some(id)).unwrap().name)
        })
        .collect();
    let names: Vec<&str> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(names.iter().filter(|n| **n == "submitted").count(), 1, "{names:?}");
    assert!(names.iter().all(|n| matches!(*n, "submitted" | "context-taken" | "no-such-context")), "{names:?}");
}

// ---- removal of a deep upload ----

/// A path of 2048 names is within the contract, so an upload of it is kept 2048 directories deep. Its removal must not
/// depend on holding one descriptor per level: a daemon under a common service limit of 1024 open files (systemd's
/// default soft `LimitNOFILE`) must still remove it when it expires. The limit is set for this test's own process.
#[test]
fn an_expired_upload_of_a_deep_tree_is_removed_under_a_1024_descriptor_limit() {
    let limit = libc::rlimit { rlim_cur: 1024, rlim_max: 1024 };
    // SAFETY: setrlimit with a valid struct; it lowers this test process's own limit
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
    let r = Rig::new("cus-deep", Opts::default());
    let deep = vec!["x"; 2048].join("/");
    let id = r.d().upload_context(&Tar::new().entry(deep.as_bytes(), b'0', b"x", 0o644, b"").end()).unwrap();
    r.clock.set_millis(1_800_000_000_000 + 61 * 60_000);
    let fresh = r.d().upload_context(&Tar::new().file("a", b"x").end()).unwrap();
    assert_eq!(r.contexts(), vec![fresh], "the expired deep upload {id} is gone, set aside or not");
}
