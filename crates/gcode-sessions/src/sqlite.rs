use crate::invalid;
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    io::Result,
    path::Path,
    ptr,
};

type Callback =
    unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;

#[cfg_attr(windows, link(name = "winsqlite3"))]
#[cfg_attr(not(windows), link(name = "sqlite3"))]
extern "C" {
    fn sqlite3_open(path: *const c_char, db: *mut *mut c_void) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: Option<Callback>,
        context: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
}

pub(super) struct Database(*mut c_void);
impl Drop for Database {
    fn drop(&mut self) {
        unsafe {
            sqlite3_close(self.0);
        }
    }
}

unsafe extern "C" fn collect(
    context: *mut c_void,
    n: c_int,
    values: *mut *mut c_char,
    _names: *mut *mut c_char,
) -> c_int {
    if n != 1 || values.is_null() || (*values).is_null() {
        return 1;
    }
    // SQLite owns each column only for the duration of this callback.
    let rows = &mut *context.cast::<Vec<Vec<u8>>>();
    rows.push(CStr::from_ptr(*values).to_bytes().to_owned());
    0
}

impl Database {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let path = CString::new(path.to_str().ok_or_else(|| invalid("invalid index path"))?)
            .map_err(|_| invalid("invalid index path"))?;
        let mut db = Self(ptr::null_mut());
        if unsafe { sqlite3_open(path.as_ptr(), &mut db.0) } != 0 {
            return Err(invalid("cannot open session index"));
        }
        db.exec("PRAGMA trusted_schema=OFF; CREATE TABLE IF NOT EXISTS summaries(id TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS flags(id TEXT PRIMARY KEY, pinned INTEGER, settled INTEGER);")?;
        Ok(db)
    }
    pub(super) fn exec(&self, sql: &str) -> Result<Vec<Vec<u8>>> {
        let sql = CString::new(sql).map_err(|_| invalid("invalid index statement"))?;
        let mut rows: Vec<Vec<u8>> = Vec::new();
        let context = ptr::from_mut(&mut rows).cast();
        // The callback executes synchronously. No pointer escapes this call.
        if unsafe {
            sqlite3_exec(
                self.0,
                sql.as_ptr(),
                Some(collect),
                context,
                ptr::null_mut(),
            )
        } != 0
        {
            let reason = unsafe { CStr::from_ptr(sqlite3_errmsg(self.0)) }.to_string_lossy();
            return Err(invalid(reason.into_owned()));
        }
        Ok(rows)
    }
}

pub(super) fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
