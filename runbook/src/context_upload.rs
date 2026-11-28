//! A context a client uploads as a plain tar archive (`POST /daemon/commands/upload-context`, story
//! a-dispatch-uploads-its-context): a client that has no directory on the daemon's host sends its context, gets an id,
//! and names the id in `context_id` of a submit or a delegation. The run copies it into its workspace as it copies a
//! `context_path` (`crate::context_copy`), and the daemon removes it afterwards.
//!
//! The archive is read in two passes. [`plan`] reads every header and checks every entry before anything is written: a
//! refusal names the entry and writes nothing. [`keep`] then writes the planned entries into a directory of its own beside
//! the uploads (`contexts/.upload-<id>/`), and renames it to `contexts/<id>/` once every entry is written, so a failure
//! leaves nothing either. The upload is `contexts/<id>/tree/` (the files) and `contexts/<id>/made` (the instant of the
//! daemon's clock it was made at, in milliseconds).
//!
//! What [`plan`] refuses (`context-entry-refused`, the entry and its kind named): an absolute path, a `..` or empty part
//! (a `//`, or a trailing `/` on an entry that is no directory), a NUL, a path over [`MAX_PATH_BYTES`] or a name over
//! [`MAX_NAME_BYTES`]; a symbolic link whose target is absolute or, resolved lexically from the link's directory, goes
//! above the root, or goes up (`..`) after any name on its way that is a symbolic link of the archive; a hard link whose target is absolute, leaves the tree or is no
//! earlier regular file of the archive; an entry whose path passes through an earlier link or file of the archive; a
//! device, a fifo, a sparse entry (typeflag `S`, or a pax record `GNU.sparse.*`) and any type that is not a regular file, a
//! directory or a link; a path twice; an entry type that is no file and declares data. A path of more than [`MAX_DEPTH`]
//! names is `context-path-too-deep`. More entries than `[delegation] copy_max_entries` (every entry it stores, and each
//! directory a path implies) or more bytes than `copy_max_bytes` (the bytes of the files as they are unpacked, a hard link
//! counting its target's again) is `context-upload-over-bound`: the upload counts every entry and byte it stores, `.git`
//! and the daemon's excluded paths included, so its count is at least the copy's and an accepted upload is not refused at
//! the copy for size. The first
//! 512-byte block decides whether the body is a tar at all (`context-not-tar`: a gzip body, an empty body, no ustar magic,
//! a checksum that does not hold); a later header that fails, data cut short or bytes after the end of the archive is
//! `context-archive-unreadable`.
//!
//! The plan holds the paths as a tree that keeps each name once, so its memory grows with the body. [`keep`] writes every
//! entry through the directory that holds it, opened one name at a time without following a link and held open, one
//! descriptor per level, while the entries below it are written; it creates each file and link with `O_EXCL`: directories
//! `0700`, a file `0700` when the archive gave it any execute bit and else `0600`; set-id and sticky bits are never
//! written. A run's workspace carries these modes, where a `context_path` copy keeps the source's.

use crate::context_copy::CopyRules;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The default of `context_upload_limit_bytes` of `runbook.toml`: the most bytes of the body of an upload. A workspace
/// archive is a `git archive` of one commit and sized like the repository: this repository's is 36,239,360 bytes
/// (2026-11-28), 5.7 times the 6 MiB + 64 KiB limit of the other commands. 64 MiB takes it and is below the copy's own
/// `copy_max_bytes` default (256 MiB).
pub const DEFAULT_LIMIT_BYTES: u64 = 64 << 20;
/// The route of the upload. It is no command of the specification: its body is the archive, not JSON.
pub const PATH: &str = "/daemon/commands/upload-context";
/// The one media type the route takes.
pub const MEDIA_TYPE: &str = "application/x-tar";
/// The longest path of an entry, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;
/// The longest name (one part of a path), in bytes: the file system's own bound.
pub const MAX_NAME_BYTES: usize = 255;
/// The most names of an entry's path (`context-path-too-deep`). The write of an upload ([`keep`]) and the removal of
/// anything under `contexts/` hold one descriptor per level of the tree, so at most this many and a few more; every one
/// of them runs under the one lock of the process ([`walks`]), so at most one such walk holds descriptors at a time, well
/// under a service's common limit of 1024.
pub const MAX_DEPTH: usize = 256;
/// How long an upload no run took is kept, in milliseconds of the daemon's clock.
pub const LIFETIME_MILLIS: i64 = 60 * 60 * 1000;
/// The directory of the uploads under the daemon's state directory.
pub const DIR: &str = "contexts";
/// The files of an upload, under `contexts/<id>/`.
pub const TREE: &str = "tree";
/// The instant an upload was made at, under `contexts/<id>/`.
pub const MADE: &str = "made";
/// The directory an upload is written into before it is renamed to its id.
const UPLOADING: &str = ".upload-";
/// The name an upload is renamed to before it is removed, so that one remover takes it.
const GONE: &str = ".gone-";
const BLOCK: usize = 512;

/// Why an upload was refused: the code of the answer and its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The first block is no tar header (`context-not-tar`).
    NotTar(String),
    /// The archive started well and then failed (`context-archive-unreadable`).
    Unreadable(String),
    /// An entry the daemon does not write (`context-entry-refused`): the entry's path as shown, its type and why.
    Entry { entry: String, kind: &'static str, why: String },
    /// Over a bound of the copy (`context-upload-over-bound`): the key of `[delegation]` and its value.
    OverBound { key: &'static str, bound: u64 },
    /// A path of more than [`MAX_DEPTH`] names (`context-path-too-deep`): the entry's path as shown.
    TooDeep { entry: String },
    /// The daemon could not keep the upload: an error of its own.
    Failed(String),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NotTar(_) => "context-not-tar",
            Refusal::Unreadable(_) => "context-archive-unreadable",
            Refusal::Entry { .. } => "context-entry-refused",
            Refusal::OverBound { .. } => "context-upload-over-bound",
            Refusal::TooDeep { .. } => "context-path-too-deep",
            Refusal::Failed(_) => "internal error",
        }
    }

    /// The HTTP status of the answer.
    pub fn status(&self) -> u16 {
        match self {
            Refusal::Failed(_) => 500,
            _ => 400,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Refusal::NotTar(why) => format!("the body is not a tar archive: {why}"),
            Refusal::Unreadable(why) => format!("the tar archive cannot be read: {why}; nothing was kept"),
            Refusal::Entry { entry, kind, why } => format!("the entry {entry:?} ({kind}) is refused: {why}; nothing was kept"),
            Refusal::OverBound { key, bound } => {
                let unit = if *key == "copy_max_bytes" { "bytes" } else { "entries" };
                format!("the archive is over the bound of {bound} {unit} ([delegation] {key}, the bound of the copy into a workspace); nothing was kept")
            }
            Refusal::TooDeep { entry } => format!("the path of the entry {entry:?} has more than {MAX_DEPTH} names; nothing was kept"),
            Refusal::Failed(why) => format!("the upload could not be kept: {why}"),
        }
    }

    /// The body of the answer: `{refused, message}`, with `entry` and `kind` for an entry, `key` and `bound` for a bound of
    /// the copy, `entry` and `bound` for a path too deep.
    pub fn body(&self) -> Value {
        let mut body = json!({"refused": self.code(), "message": self.message()});
        match self {
            Refusal::Entry { entry, kind, .. } => {
                body["entry"] = json!(entry);
                body["kind"] = json!(kind);
            }
            Refusal::OverBound { key, bound } => {
                body["key"] = json!(key);
                body["bound"] = json!(bound);
            }
            Refusal::TooDeep { entry } => {
                body["entry"] = json!(entry);
                body["bound"] = json!(MAX_DEPTH);
            }
            _ => {}
        }
        body
    }
}

/// Whether `text` is an upload id: a UUID in its canonical form (lower case, hyphens), so no other text names a path.
pub fn is_id(text: &str) -> bool {
    uuid::Uuid::parse_str(text).is_ok_and(|u| u.hyphenated().to_string() == text)
}

/// A path as a refusal shows it: lossy text, a control character as `?`, at most 256 characters.
fn shown(path: &[u8]) -> String {
    let text = String::from_utf8_lossy(path);
    let mut out: String = text.chars().take(256).map(|c| if c.is_control() { '?' } else { c }).collect();
    if text.chars().count() > 256 {
        out.push_str("...");
    }
    out
}

// ---- reading the archive ----

/// What is written for one planned entry.
#[derive(Clone, Debug)]
enum Kind {
    Dir,
    /// A regular file: its bytes are `body[at..at + len]`.
    File { at: usize, len: usize, exec: bool },
    Symlink(Vec<u8>),
    /// A hard link to the earlier file at this node.
    Hardlink(u32),
}

/// One planned entry: the node of the tree it writes.
#[derive(Clone, Debug)]
struct Entry {
    node: u32,
    kind: Kind,
}

/// What a path of the archive is, as the archive has made it so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    /// A directory a later path implies, not (yet) an entry of its own.
    Implied,
    Dir,
    File(u64),
    Symlink,
    Hardlink(u64),
}

/// The root of the tree of an archive's paths.
const ROOT: u32 = 0;

/// One path of the archive: its own name once, its parent and its children by name, so the plan holds each name of the
/// archive once and its memory grows with the body, never with the square of a path's depth.
#[derive(Debug)]
struct TreeNode {
    parent: u32,
    name: Box<[u8]>,
    node: Node,
    children: HashMap<Box<[u8]>, u32>,
}

/// The tree of the paths of an archive: the root (`ROOT`) and every path the archive names or implies.
#[derive(Debug)]
struct Tree {
    nodes: Vec<TreeNode>,
}

impl Tree {
    fn new() -> Tree {
        Tree { nodes: vec![TreeNode { parent: ROOT, name: Box::default(), node: Node::Dir, children: HashMap::new() }] }
    }

    fn child(&self, at: u32, name: &[u8]) -> Option<u32> {
        self.nodes[at as usize].children.get(name).copied()
    }

    fn node(&self, at: u32) -> Node {
        self.nodes[at as usize].node
    }

    fn add(&mut self, parent: u32, name: &[u8], node: Node) -> u32 {
        let id = u32::try_from(self.nodes.len()).expect("fewer nodes than copy_max_entries");
        self.nodes.push(TreeNode { parent, name: name.into(), node, children: HashMap::new() });
        self.nodes[parent as usize].children.insert(name.into(), id);
        id
    }

    /// The nodes from the root (left out) down to `at` (included).
    fn chain(&self, mut at: u32) -> Vec<u32> {
        let mut out = Vec::new();
        while at != ROOT {
            out.push(at);
            at = self.nodes[at as usize].parent;
        }
        out.reverse();
        out
    }

    /// The path of `at` as a refusal shows it.
    fn shown(&self, at: u32) -> String {
        let names: Vec<&[u8]> = self.chain(at).iter().map(|n| &*self.nodes[*n as usize].name).collect();
        shown(&names.join(&b'/'))
    }
}

/// The entries of an archive, every one checked, in the order they are written.
#[derive(Debug)]
pub struct Plan {
    tree: Tree,
    entries: Vec<Entry>,
    /// The entries written, implied directories included.
    pub entries_count: u64,
    /// The bytes of the files, a hard link counting its target's.
    pub bytes: u64,
}

/// What an extended header (pax `x`, GNU `L` and `K`) says of the next entry.
#[derive(Default)]
struct Pending<'a> {
    path: Option<&'a [u8]>,
    link: Option<&'a [u8]>,
    size: Option<u64>,
    sparse: bool,
    any: bool,
}

/// The bytes of a header field up to its first NUL.
fn text(field: &[u8]) -> &[u8] {
    field.iter().position(|b| *b == 0).map_or(field, |n| &field[..n])
}

/// A numeric field: octal digits after leading spaces, ended by a NUL or a space, or GNU's base-256 form (the high bit of
/// the first byte set). An empty field is 0. None for anything else, or a negative or too large number.
fn number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        if field[0] == 0xff {
            return None;
        }
        return field[1..].iter().try_fold(u64::from(field[0] & 0x7f), |n, b| n.checked_mul(256)?.checked_add(u64::from(*b)));
    }
    let digits = field.iter().skip_while(|b| **b == b' ');
    let mut n: u64 = 0;
    let mut ended = false;
    for b in digits {
        match b {
            b'0'..=b'7' if !ended => n = n.checked_mul(8)?.checked_add(u64::from(b - b'0'))?,
            0 | b' ' => ended = true,
            _ => return None,
        }
    }
    Some(n)
}

fn has_magic(h: &[u8]) -> bool {
    &h[257..262] == b"ustar" && matches!(h[262], 0 | b' ')
}

/// Whether the posix prefix field holds a part of the name: ustar `ustar\0`, not GNU's `ustar ` (there the field holds
/// other data).
fn is_posix(h: &[u8]) -> bool {
    h[262] == 0
}

fn checksum_holds(h: &[u8]) -> bool {
    let Some(stored) = number(&h[148..156]) else { return false };
    let unsigned: u64 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
    let signed: i64 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { i64::from(*b as i8) }).sum();
    stored == unsigned || i64::try_from(stored).is_ok_and(|s| s == signed)
}

/// One record of a pax extended header: its key and its value.
type PaxRecord<'a> = (&'a [u8], &'a [u8]);

/// The records of a pax extended header: `<length> <key>=<value>\n`.
fn pax_records(data: &[u8]) -> Result<Vec<PaxRecord<'_>>, String> {
    let bad = || "an extended header (pax) whose records cannot be read".to_owned();
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if rest.iter().all(|b| *b == 0) {
            break;
        }
        let space = rest.iter().position(|b| *b == b' ').ok_or_else(bad)?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
        if len <= space + 2 || len > rest.len() || rest[len - 1] != b'\n' {
            return Err(bad());
        }
        let record = &rest[space + 1..len - 1];
        let eq = record.iter().position(|b| *b == b'=').ok_or_else(bad)?;
        out.push((&record[..eq], &record[eq + 1..]));
        rest = &rest[len..];
    }
    Ok(out)
}

/// The type of an entry as a refusal names it.
fn kind_of(typeflag: u8, sparse: bool) -> &'static str {
    if sparse {
        return "sparse";
    }
    match typeflag {
        b'0' | 0 => "file",
        b'5' => "directory",
        b'2' => "symlink",
        b'1' => "hardlink",
        b'3' => "character-device",
        b'4' => "block-device",
        b'6' => "fifo",
        b'S' => "sparse",
        _ => "other",
    }
}

/// The parts of an entry's path: why it is refused, or its names with each `.` left out (an empty list is the root).
fn parts_of(path: &[u8], dir: bool) -> Result<Vec<&[u8]>, String> {
    if path.is_empty() {
        return Err("the path is empty".to_owned());
    }
    if path.contains(&0) {
        return Err("the path holds a NUL byte".to_owned());
    }
    if path.len() > MAX_PATH_BYTES {
        return Err(format!("the path is {} bytes, longer than {MAX_PATH_BYTES}", path.len()));
    }
    if path[0] == b'/' {
        return Err("the path is absolute".to_owned());
    }
    let body = if dir { path.strip_suffix(b"/").unwrap_or(path) } else { path };
    let mut parts = Vec::new();
    for part in body.split(|b| *b == b'/') {
        match part {
            b"" => return Err("the path has an empty part (a // or a trailing / on an entry that is no directory)".to_owned()),
            b".." => return Err("the path has a .. part".to_owned()),
            b"." => {}
            name if name.len() > MAX_NAME_BYTES => return Err(format!("a name of the path is longer than {MAX_NAME_BYTES} bytes")),
            name => parts.push(name),
        }
    }
    Ok(parts)
}

/// Checks of a link's target that need no other entry: why it is refused.
fn target_text(target: &[u8], what: &str) -> Result<(), String> {
    if target.is_empty() {
        return Err(format!("the target of the {what} is empty"));
    }
    if target.contains(&0) {
        return Err(format!("the target of the {what} holds a NUL byte"));
    }
    if target.len() > MAX_PATH_BYTES {
        return Err(format!("the target of the {what} is longer than {MAX_PATH_BYTES} bytes"));
    }
    if target[0] == b'/' {
        return Err(format!("the target of the {what} is absolute: it leaves the tree"));
    }
    Ok(())
}

/// The lexical walk of a symbolic link's target from the directory that holds the link, `depth` names below the root:
/// `Err` when it goes above the root.
fn walk_target(depth: usize, target: &[u8]) -> Result<(), String> {
    let mut depth = depth;
    for part in target.split(|b| *b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => depth = depth.checked_sub(1).ok_or_else(|| "the target of the symbolic link leaves the tree".to_owned())?,
            _ => depth += 1,
        }
    }
    Ok(())
}

/// The walk of a symbolic link's target through the tree of the whole archive, from the directory `parent` that holds
/// the link: `Err` when it goes above the root, or goes up (`..`) after it passed a symbolic link of the archive, where
/// the real walk would go up from that link's target and not from the name.
fn walk_target_in(tree: &Tree, parent: u32, target: &[u8]) -> Result<(), String> {
    // the nodes from the root to where the walk is; None below a name the archive does not hold
    let mut at: Vec<Option<u32>> = std::iter::once(Some(ROOT)).chain(tree.chain(parent).into_iter().map(Some)).collect();
    let mut through: Option<u32> = None;
    for part in target.split(|b| *b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                if let Some(link) = through {
                    return Err(format!("the target of the symbolic link goes up (..) after the symbolic link {:?} of the archive: through a link it can leave the tree", tree.shown(link)));
                }
                if at.len() == 1 {
                    return Err("the target of the symbolic link leaves the tree".to_owned());
                }
                at.pop();
            }
            name => {
                let next = at.last().copied().flatten().and_then(|n| tree.child(n, name));
                if let Some(n) = next.filter(|n| tree.node(*n) == Node::Symlink) {
                    through.get_or_insert(n);
                }
                at.push(next);
            }
        }
    }
    Ok(())
}

struct Planner<'r> {
    rules: &'r CopyRules,
    tree: Tree,
    entries: Vec<Entry>,
    /// The symbolic links in archive order (their node, target and shown path): their targets are walked again once
    /// every link is known.
    links: Vec<(u32, Vec<u8>, String)>,
    count: u64,
    bytes: u64,
}

impl Planner<'_> {
    fn over_entries(&self) -> Result<(), Refusal> {
        if self.count > self.rules.max_entries {
            return Err(Refusal::OverBound { key: "copy_max_entries", bound: self.rules.max_entries });
        }
        Ok(())
    }

    fn add_bytes(&mut self, n: u64) -> Result<(), Refusal> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > self.rules.max_bytes {
            return Err(Refusal::OverBound { key: "copy_max_bytes", bound: self.rules.max_bytes });
        }
        Ok(())
    }

    /// One entry header: `name` and `link` as the headers before it gave them, `data` its bytes.
    fn entry(&mut self, h: &[u8], typeflag: u8, name: &[u8], link: &[u8], sparse: bool, data: (usize, usize)) -> Result<(), Refusal> {
        let kind = kind_of(typeflag, sparse);
        let entry = shown(name);
        let refuse = |why: String| Refusal::Entry { entry: entry.clone(), kind, why };
        match kind {
            "sparse" => return Err(refuse("a sparse entry is not taken".to_owned())),
            "character-device" | "block-device" | "fifo" => return Err(refuse(format!("a {} is not taken: an upload holds directories, regular files and links", kind.replace('-', " ")))),
            "other" => return Err(refuse(format!("the entry type {:?} is not taken: an upload holds directories, regular files and links", char::from(typeflag)))),
            _ => {}
        }
        let parts = parts_of(name, kind == "directory").map_err(refuse)?;
        if parts.len() > MAX_DEPTH {
            return Err(Refusal::TooDeep { entry: entry.clone() });
        }
        if kind != "file" && data.1 > 0 {
            return Err(refuse(format!("an entry of the type {kind} declares {} bytes of data", data.1)));
        }
        let Some((last, dirs)) = parts.split_last() else {
            // `./`: the root itself
            return if kind == "directory" { Ok(()) } else { Err(refuse("the path names the root of the archive".to_owned())) };
        };
        // the directories it passes through: none may be a link or a file of the archive
        let mut at = ROOT;
        let mut missing = dirs.len();
        for (i, part) in dirs.iter().enumerate() {
            match self.tree.child(at, part) {
                Some(n) => match self.tree.node(n) {
                    Node::Symlink | Node::Hardlink(_) => return Err(refuse(format!("the path passes through the link {:?} written earlier: no entry is written through a link", self.tree.shown(n)))),
                    Node::File(_) => return Err(refuse(format!("the path passes through the file {:?} of the archive", self.tree.shown(n)))),
                    _ => at = n,
                },
                None => {
                    missing = i;
                    break;
                }
            }
        }
        if missing == dirs.len() {
            if let Some(n) = self.tree.child(at, last) {
                if self.tree.node(n) == Node::Implied && kind == "directory" {
                    // a directory a path before it implied: it is written already
                    self.tree.nodes[n as usize].node = Node::Dir;
                    return Ok(());
                }
                return Err(refuse("the path is in the archive twice".to_owned()));
            }
        }
        let (node, planned) = match kind {
            "file" => {
                let mode = number(&h[100..108]).ok_or_else(|| refuse("its mode cannot be read".to_owned()))?;
                self.add_bytes(data.1 as u64)?;
                (Node::File(data.1 as u64), Kind::File { at: data.0, len: data.1, exec: mode & 0o111 != 0 })
            }
            "directory" => (Node::Dir, Kind::Dir),
            "symlink" => {
                target_text(link, "symbolic link").map_err(refuse)?;
                walk_target(dirs.len(), link).map_err(refuse)?;
                (Node::Symlink, Kind::Symlink(link.to_vec()))
            }
            _ => {
                // a hard link: its target is a path of the archive, from its root, through no link
                target_text(link, "hard link").map_err(refuse)?;
                let mut target: Vec<u32> = Vec::new();
                for part in link.split(|b| *b == b'/') {
                    match part {
                        b"" | b"." => {}
                        b".." => {
                            if target.pop().is_none() {
                                return Err(refuse("the target of the hard link leaves the tree".to_owned()));
                            }
                        }
                        name => match self.tree.child(target.last().copied().unwrap_or(ROOT), name) {
                            Some(n) => target.push(n),
                            None => return Err(refuse("the target of the hard link is no earlier entry of the archive".to_owned())),
                        },
                    }
                }
                let Some(&target) = target.last() else { return Err(refuse("the target of the hard link is the root of the archive".to_owned())) };
                let size = match self.tree.node(target) {
                    Node::File(n) | Node::Hardlink(n) => n,
                    _ => return Err(refuse("the target of the hard link is no regular file of the archive".to_owned())),
                };
                self.add_bytes(size)?;
                (Node::Hardlink(size), Kind::Hardlink(target))
            }
        };
        for part in &dirs[missing..] {
            at = self.tree.add(at, part, Node::Implied);
            self.entries.push(Entry { node: at, kind: Kind::Dir });
            self.count += 1;
        }
        self.count += 1;
        self.over_entries()?;
        let n = self.tree.add(at, last, node);
        if node == Node::Symlink {
            self.links.push((n, link.to_vec(), entry.clone()));
        }
        self.entries.push(Entry { node: n, kind: planned });
        Ok(())
    }

    /// The walk of every symbolic link's target again, now that every link of the archive is known.
    fn finish(self) -> Result<Plan, Refusal> {
        for (n, target, entry) in &self.links {
            let parent = self.tree.nodes[*n as usize].parent;
            walk_target_in(&self.tree, parent, target).map_err(|why| Refusal::Entry { entry: entry.clone(), kind: "symlink", why })?;
        }
        Ok(Plan { tree: self.tree, entries: self.entries, entries_count: self.count, bytes: self.bytes })
    }
}

/// Reads `body` as a plain tar archive and checks every entry under the bounds of the copy (`rules`); nothing is written.
pub fn plan(body: &[u8], rules: &CopyRules) -> Result<Plan, Refusal> {
    if body.starts_with(&[0x1f, 0x8b]) {
        return Err(Refusal::NotTar("it is gzip-compressed (its first bytes are 1f 8b): the daemon takes a plain tar, as `git archive --format=tar` makes it; send it without gzip".to_owned()));
    }
    if body.is_empty() {
        return Err(Refusal::NotTar("the body is empty".to_owned()));
    }
    if body.len() < BLOCK {
        return Err(Refusal::NotTar(format!("the body is {} bytes, shorter than one 512-byte block", body.len())));
    }
    let mut p = Planner { rules, tree: Tree::new(), entries: Vec::new(), links: Vec::new(), count: 0, bytes: 0 };
    let mut pending = Pending::default();
    let mut at = 0usize;
    loop {
        let Some(h) = body.get(at..at + BLOCK) else {
            return Err(Refusal::Unreadable(format!("it ends at byte {at} without its end (two zero blocks): truncated")));
        };
        if h.iter().all(|b| *b == 0) {
            if pending.any {
                return Err(Refusal::Unreadable("an extended header has no entry after it".to_owned()));
            }
            if body[at..].iter().any(|b| *b != 0) {
                return Err(Refusal::Unreadable(format!("bytes that are not zero follow the end of the archive at byte {at}")));
            }
            break;
        }
        let first = at == 0;
        let fail = |why: String| if first { Refusal::NotTar(why) } else { Refusal::Unreadable(why) };
        if !has_magic(h) {
            return Err(fail(format!("the header at byte {at} has no ustar magic")));
        }
        if !checksum_holds(h) {
            return Err(fail(format!("the checksum of the header at byte {at} does not hold")));
        }
        let typeflag = h[156];
        let extended = matches!(typeflag, b'x' | b'g' | b'L' | b'K');
        let declared = number(&h[124..136]).ok_or_else(|| Refusal::Unreadable(format!("the size of the header at byte {at} cannot be read")))?;
        let size = if extended { declared } else { pending.size.unwrap_or(declared) };
        let truncated = || Refusal::Unreadable(format!("it ends inside the data of the entry at byte {at}: truncated"));
        let len = usize::try_from(size).ok().filter(|n| *n <= body.len()).ok_or_else(truncated)?;
        let data_at = at + BLOCK;
        let end = data_at.checked_add(len.div_ceil(BLOCK) * BLOCK).filter(|e| *e <= body.len()).ok_or_else(truncated)?;
        let data = &body[data_at..data_at + len];
        match typeflag {
            b'x' => {
                for (key, value) in pax_records(data).map_err(Refusal::Unreadable)? {
                    match key {
                        b"path" => pending.path = Some(value),
                        b"linkpath" => pending.link = Some(value),
                        b"size" => {
                            let n = std::str::from_utf8(value).ok().and_then(|s| s.parse().ok()).ok_or_else(|| Refusal::Unreadable("the size of an extended header (pax) cannot be read".to_owned()))?;
                            pending.size = Some(n);
                        }
                        k if k.starts_with(b"GNU.sparse.") => pending.sparse = true,
                        _ => {}
                    }
                }
                pending.any = true;
            }
            b'g' => {
                for (key, _) in pax_records(data).map_err(Refusal::Unreadable)? {
                    if matches!(key, b"path" | b"linkpath" | b"size") || key.starts_with(b"GNU.sparse.") {
                        return Err(Refusal::Unreadable(format!("a global extended header names {:?}, which would change every entry after it", shown(key))));
                    }
                }
            }
            b'L' | b'K' => {
                let mut name = data;
                while let Some(rest) = name.strip_suffix(&[0]) {
                    name = rest;
                }
                if typeflag == b'L' {
                    pending.path = Some(name);
                } else {
                    pending.link = Some(name);
                }
                pending.any = true;
            }
            _ => {
                let name: Vec<u8> = match pending.path {
                    Some(path) => path.to_vec(),
                    None => {
                        let (name, prefix) = (text(&h[..100]), if is_posix(h) { text(&h[345..500]) } else { b"" });
                        if prefix.is_empty() {
                            name.to_vec()
                        } else {
                            [prefix, b"/", name].concat()
                        }
                    }
                };
                let link = pending.link.unwrap_or_else(|| text(&h[157..257]));
                p.entry(h, typeflag, &name, link, pending.sparse, (data_at, len))?;
                pending = Pending::default();
            }
        }
        at = end;
    }
    p.finish()
}

// ---- writing it ----

fn c_name(name: &[u8]) -> Result<CString, String> {
    CString::new(name).map_err(|_| "a name holds a NUL byte".to_owned())
}

fn os_error(what: &str, name: &[u8]) -> String {
    format!("{what} {}: {}", shown(name), std::io::Error::last_os_error())
}

/// The directory `name` under `dir`, opened without following a link.
fn open_dir_at(dir: &File, name: &[u8]) -> Result<File, String> {
    let c = c_name(name)?;
    // SAFETY: openat on a descriptor the caller owns and a NUL-terminated name; the new descriptor is owned by the File.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(os_error("open", name));
    }
    // SAFETY: fd is a descriptor openat just returned and nothing else owns.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// The open directories of the write, from the root down: each node with its descriptor, one per level.
struct Open<'a> {
    root: &'a File,
    dirs: Vec<(u32, File)>,
}

impl Open<'_> {
    /// The deepest open directory of the first `keep` levels.
    fn at(&self, keep: usize) -> &File {
        if keep == 0 { self.root } else { &self.dirs[keep - 1].1 }
    }

    /// How many levels of `chain` (nodes from the root down) are open already.
    fn common(&self, chain: &[u32]) -> usize {
        self.dirs.iter().zip(chain).take_while(|((n, _), c)| n == *c).count()
    }

    /// Opens the directory at the end of `chain`: the levels open already are kept, the others below them are opened one
    /// name at a time, none of them followed when it is a link.
    fn to(&mut self, tree: &Tree, chain: &[u32]) -> Result<(), String> {
        let keep = self.common(chain);
        self.dirs.truncate(keep);
        for n in &chain[keep..] {
            let next = open_dir_at(self.at(self.dirs.len()), &tree.nodes[*n as usize].name)?;
            self.dirs.push((*n, next));
        }
        Ok(())
    }
}

fn set_mode(file: &File, mode: u32) -> Result<(), String> {
    file.set_permissions(std::fs::Permissions::from_mode(mode)).map_err(|e| format!("a mode: {e}"))
}

/// Writes `entry` into the deepest directory of `open`, which holds it.
fn write_entry(tree: &Tree, open: &Open, entry: &Entry, body: &[u8]) -> Result<(), String> {
    let dir = open.at(open.dirs.len());
    let name = &*tree.nodes[entry.node as usize].name;
    let c = c_name(name)?;
    match &entry.kind {
        Kind::Dir => {
            // SAFETY: mkdirat on a descriptor the caller owns and a NUL-terminated name.
            if unsafe { libc::mkdirat(dir.as_raw_fd(), c.as_ptr(), 0o700) } != 0 {
                return Err(os_error("mkdir", name));
            }
            set_mode(&open_dir_at(dir, name)?, 0o700)
        }
        Kind::File { at, len, exec } => {
            // SAFETY: openat on a descriptor the caller owns and a NUL-terminated name; O_EXCL never opens what exists.
            let fd = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
            if fd < 0 {
                return Err(os_error("create", name));
            }
            // SAFETY: fd is a descriptor openat just returned and nothing else owns.
            let mut file = unsafe { File::from_raw_fd(fd) };
            file.write_all(&body[*at..*at + *len]).map_err(|e| format!("write {}: {e}", shown(name)))?;
            set_mode(&file, if *exec { 0o700 } else { 0o600 })
        }
        Kind::Symlink(target) => {
            let t = c_name(target)?;
            // SAFETY: symlinkat with two NUL-terminated strings and a descriptor the caller owns.
            if unsafe { libc::symlinkat(t.as_ptr(), dir.as_raw_fd(), c.as_ptr()) } != 0 {
                return Err(os_error("symlink", name));
            }
            Ok(())
        }
        Kind::Hardlink(target) => {
            // the target's directory: from the deepest level it shares with the open ones, one name at a time
            let chain = tree.chain(tree.nodes[*target as usize].parent);
            let keep = open.common(&chain);
            let mut from: Option<File> = None;
            for n in &chain[keep..] {
                let next = open_dir_at(from.as_ref().unwrap_or_else(|| open.at(keep)), &tree.nodes[*n as usize].name)?;
                from = Some(next);
            }
            let from = from.as_ref().unwrap_or_else(|| open.at(keep));
            let t = c_name(&tree.nodes[*target as usize].name)?;
            // SAFETY: linkat with descriptors the caller owns and NUL-terminated names; flags 0 follows no link.
            if unsafe { libc::linkat(from.as_raw_fd(), t.as_ptr(), dir.as_raw_fd(), c.as_ptr(), 0) } != 0 {
                return Err(os_error("link", name));
            }
            Ok(())
        }
    }
}

/// Writes the planned entries into the empty directory `tree`, holding one descriptor per level of the entry it writes.
fn write(plan: &Plan, body: &[u8], tree: &Path) -> Result<(), String> {
    let root = File::open(tree).map_err(|e| format!("the tree: {e}"))?;
    let mut open = Open { root: &root, dirs: Vec::new() };
    for entry in &plan.entries {
        let chain = plan.tree.chain(plan.tree.nodes[entry.node as usize].parent);
        open.to(&plan.tree, &chain)?;
        write_entry(&plan.tree, &open, entry, body)?;
    }
    Ok(())
}

/// A directory of the daemon's own, mode 0700, its parents made as needed.
pub fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

/// Keeps the planned upload as `contexts/<id>/`: written into `contexts/.upload-<id>/` first and renamed once every entry
/// and the instant it was made (`made_millis`) are written, so a failure leaves no upload: what it wrote stays under
/// [`uploading`] for the caller to remove. The caller holds [`walks`].
pub fn keep(plan: &Plan, body: &[u8], contexts: &Path, id: &str, made_millis: i64) -> Result<(), Refusal> {
    let tmp = uploading(contexts, id);
    let kept = (|| -> Result<(), String> {
        std::fs::DirBuilder::new().mode(0o700).create(&tmp).map_err(|e| format!("the upload's directory: {e}"))?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("the upload's directory: {e}"))?;
        let tree = tmp.join(TREE);
        std::fs::DirBuilder::new().mode(0o700).create(&tree).map_err(|e| format!("the upload's tree: {e}"))?;
        std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("the upload's tree: {e}"))?;
        write(plan, body, &tree)?;
        let mut made = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(tmp.join(MADE)).map_err(|e| format!("the upload's instant: {e}"))?;
        set_mode(&made, 0o600)?;
        writeln!(made, "{made_millis}").map_err(|e| format!("the upload's instant: {e}"))?;
        std::fs::rename(&tmp, contexts.join(id)).map_err(|e| format!("the upload's directory: {e}"))
    })();
    kept.map_err(Refusal::Failed)
}

/// The directory [`keep`] writes the upload `id` into before it renames it: what a failed write leaves there is the
/// caller's to remove (`Daemon::discard`).
pub fn uploading(contexts: &Path, id: &str) -> PathBuf {
    contexts.join(format!("{UPLOADING}{id}"))
}

/// The lock of every walk that holds a descriptor per level under `contexts/`: the write of an upload ([`keep`]) and every
/// removal. One for the process, so the uploads and removals of every daemon in it take turns.
pub fn walks() -> std::sync::MutexGuard<'static, ()> {
    static WALKS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WALKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The instant the upload at `dir` was made, in milliseconds of the daemon's clock; none when it cannot be read.
pub fn made_of(dir: &Path) -> Option<i64> {
    let path = dir.join(MADE);
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Whether the upload at `dir` was made less than [`LIFETIME_MILLIS`] before `now`.
pub fn young(dir: &Path, now: i64) -> bool {
    made_of(dir).is_some_and(|made| now.saturating_sub(made) < LIFETIME_MILLIS)
}

/// The files of the upload at `dir`, when it holds them: `dir/tree`, a directory and no link.
pub fn tree_of(dir: &Path) -> Option<PathBuf> {
    let tree = dir.join(TREE);
    std::fs::symlink_metadata(&tree).ok().filter(|m| m.is_dir()).map(|_| tree)
}

/// Whether `name` under `contexts/` is a leftover: what a write or a removal left that failed or ran when the daemon
/// stopped. Read under [`walks`], no write or removal is running, so every such name is one.
pub fn is_leftover(name: &str) -> bool {
    name.starts_with(UPLOADING) || name.starts_with(GONE)
}

/// Takes the upload `id` out of `contexts/` by one rename, so a second remover finds nothing: the path to remove, or none
/// when it is not there.
pub fn set_aside(contexts: &Path, id: &str) -> Option<PathBuf> {
    if !is_id(id) {
        return None;
    }
    let gone = contexts.join(format!("{GONE}{id}-{}", uuid::Uuid::now_v7()));
    std::fs::rename(contexts.join(id), &gone).ok().map(|()| gone)
}

/// Removes what an upload left at `path` (set aside, or a leftover): `Err` names what failed, and `path` is still there
/// to be removed again. The removal holds one descriptor per level of the tree, at most [`MAX_DEPTH`] and a few more;
/// the caller holds [`walks`].
pub fn discard(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
