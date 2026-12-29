//! Reads other programs' SQLite files with the library Windows itself has. Nothing is written, not even beside them.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, s, w};

type Handle = *mut c_void;

struct Lib {
    open: unsafe extern "system" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int,
    close: unsafe extern "system" fn(Handle) -> c_int,
    timeout: unsafe extern "system" fn(Handle, c_int) -> c_int,
    prepare: unsafe extern "system" fn(Handle, *const c_char, c_int, *mut Handle, *mut *const c_char) -> c_int,
    bind: unsafe extern "system" fn(Handle, c_int, i64) -> c_int,
    step: unsafe extern "system" fn(Handle) -> c_int,
    finalize: unsafe extern "system" fn(Handle) -> c_int,
    kind: unsafe extern "system" fn(Handle, c_int) -> c_int,
    int: unsafe extern "system" fn(Handle, c_int) -> i64,
    blob: unsafe extern "system" fn(Handle, c_int) -> *const u8,
    bytes: unsafe extern "system" fn(Handle, c_int) -> c_int,
}

const READ_ONLY: c_int = 0x1;
const URI: c_int = 0x40;
const ROW: c_int = 100;
const DONE: c_int = 101;
const NULL: c_int = 5;

/// None: this Windows has none.
fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let l = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        // Each is what its name says in SQLite's own documentation.
        let f = |name: PCSTR| GetProcAddress(l, name);
        Some(Lib {
            open: std::mem::transmute(f(s!("sqlite3_open_v2"))?),
            close: std::mem::transmute(f(s!("sqlite3_close_v2"))?),
            timeout: std::mem::transmute(f(s!("sqlite3_busy_timeout"))?),
            prepare: std::mem::transmute(f(s!("sqlite3_prepare_v2"))?),
            bind: std::mem::transmute(f(s!("sqlite3_bind_int64"))?),
            step: std::mem::transmute(f(s!("sqlite3_step"))?),
            finalize: std::mem::transmute(f(s!("sqlite3_finalize"))?),
            kind: std::mem::transmute(f(s!("sqlite3_column_type"))?),
            int: std::mem::transmute(f(s!("sqlite3_column_int64"))?),
            blob: std::mem::transmute(f(s!("sqlite3_column_blob"))?),
            bytes: std::mem::transmute(f(s!("sqlite3_column_bytes"))?),
        })
    })
    .as_ref()
}

pub struct Sql {
    lib: &'static Lib,
    db: Handle,
}

/// The one a query is at.
pub struct Row<'a> {
    lib: &'static Lib,
    at: Handle,
    of: std::marker::PhantomData<&'a ()>,
}

/// The file beside a database, by its ending.
pub fn beside(path: &Path, end: &str) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(end);
    s.into()
}

/// `C:\a b\c.db` as `file:///C:/a%20b/c.db`.
fn uri(path: &Path) -> Option<String> {
    let mut s = String::from("file:///");
    for b in path.to_str()?.bytes() {
        match b {
            b'\\' | b'/' => s.push('/'),
            b':' | b'.' | b'-' | b'_' => s.push(b as char),
            _ if b.is_ascii_alphanumeric() => s.push(b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    Some(s)
}

impl Sql {
    pub fn open(path: &Path) -> Option<Sql> {
        let lib = lib()?;
        // What was written last is in the file beside it while its program has it open. Without one there is nothing
        // more to read, and SQLite would make both files and leave them there: it is told that nothing will change.
        let live = || std::fs::metadata(beside(path, "-wal")).is_ok_and(|m| m.len() > 0) && beside(path, "-shm").is_file();
        let was = live();
        let name = CString::new(uri(path)? + if was { "?mode=ro" } else { "?mode=ro&immutable=1" }).ok()?;
        let mut db = std::ptr::null_mut();
        unsafe {
            let r = (lib.open)(name.as_ptr(), &mut db, READ_ONLY | URI, std::ptr::null());
            // There is one to close even if it failed.
            let s = Sql { lib, db };
            // They are not touched before the first query: if its program has just closed it, it is read the next time.
            (r == 0 && was == live()).then(|| {
                (lib.timeout)(db, 50);
                s
            })
        }
    }

    /// Gives `each` every row of `query`, whose `?1` is `with`. False: not all of them could be read.
    pub fn each(&self, query: &str, with: i64, mut each: impl FnMut(&Row)) -> bool {
        let Ok(q) = CString::new(query) else { return false };
        let mut at = std::ptr::null_mut();
        unsafe {
            if (self.lib.prepare)(self.db, q.as_ptr(), -1, &mut at, std::ptr::null_mut()) != 0 {
                return false;
            }
            let mut r = (self.lib.bind)(at, 1, with);
            if r == 0 {
                loop {
                    r = (self.lib.step)(at);
                    if r != ROW {
                        break;
                    }
                    each(&Row { lib: self.lib, at, of: std::marker::PhantomData });
                }
            }
            (self.lib.finalize)(at);
            r == DONE
        }
    }
}

impl Drop for Sql {
    fn drop(&mut self) {
        unsafe { (self.lib.close)(self.db) };
    }
}

impl Row<'_> {
    pub fn int(&self, i: i32) -> Option<i64> {
        unsafe { ((self.lib.kind)(self.at, i) != NULL).then(|| (self.lib.int)(self.at, i)) }
    }

    /// Text is its UTF-8.
    pub fn bytes(&self, i: i32) -> &[u8] {
        unsafe {
            let p = (self.lib.blob)(self.at, i);
            let n = (self.lib.bytes)(self.at, i);
            if p.is_null() || n <= 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
        }
    }
}

/// For tests: does what `text` says to the database at `path`, made if it is not there.
#[cfg(test)]
pub fn make(path: &Path, text: &str) {
    let l = lib().unwrap();
    let name = CString::new(uri(path).unwrap()).unwrap();
    let mut db = std::ptr::null_mut();
    unsafe {
        assert_eq!((l.open)(name.as_ptr(), &mut db, 0x2 | 0x4 | URI, std::ptr::null()), 0);
        for one in text.split(';').filter(|t| !t.trim().is_empty()) {
            let (q, mut at) = (CString::new(one).unwrap(), std::ptr::null_mut());
            assert_eq!((l.prepare)(db, q.as_ptr(), -1, &mut at, std::ptr::null_mut()), 0, "{one}");
            while (l.step)(at) == ROW {}
            assert_eq!((l.finalize)(at), 0, "{one}");
        }
        (l.close)(db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("mine-context-sql-{} 한글 #1%", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a b.db");
        make(&p, "pragma journal_mode=wal; create table t(a integer, b blob, c text); insert into t values(1, x'0102', '가'); insert into t values(7, null, null)");
        let names = || std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name()).collect::<Vec<_>>();
        assert_eq!(names(), ["a b.db"]);
        let mut all = Vec::new();
        assert!(Sql::open(&p).unwrap().each("select a, b, c from t where a >= ?1 order by a", 1, |r| all.push((r.int(0), r.bytes(1).to_vec(), String::from_utf8(r.bytes(2).to_vec()).unwrap(), r.int(1).is_some()))));
        assert_eq!(all, [(Some(1), vec![1, 2], "가".into(), true), (Some(7), vec![], String::new(), false)]);
        assert_eq!(names(), ["a b.db"]);
        // Not such a table, no database at all, none there.
        assert!(!Sql::open(&p).unwrap().each("select x from y where 1=?1", 0, |_| ()));
        std::fs::write(dir.join("n.db"), "no").unwrap();
        assert!(!Sql::open(&dir.join("n.db")).is_some_and(|s| s.each("select a from t where a>?1", 0, |_| ())));
        assert!(Sql::open(&dir.join("none.db")).is_none());
        assert_eq!(names().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
