use super::invalid;
use std::io::Result;

#[cfg(not(windows))]
pub struct Zone(jiff::tz::TimeZone);

#[cfg(not(windows))]
impl Zone {
    pub fn open(name: &str) -> Result<Self> {
        jiff::tz::TimeZone::get(name)
            .map(Self)
            .map_err(|e| invalid(e.to_string()))
    }

    pub fn offset(&mut self, instant: i64) -> Result<i64> {
        let t = jiff::Timestamp::from_second(instant).map_err(|e| invalid(e.to_string()))?;
        Ok(self.0.to_offset(t).seconds().into())
    }
}

#[cfg(windows)]
pub use windows::Zone;

#[cfg(windows)]
mod windows {
    use super::{invalid, Result};
    use std::ffi::c_void;

    #[link(name = "icu")]
    extern "C" {
        fn ucal_getCanonicalTimeZoneID(
            id: *const u16,
            len: i32,
            result: *mut u16,
            cap: i32,
            known: *mut i8,
            status: *mut i32,
        ) -> i32;
        fn ucal_open(
            id: *const u16,
            len: i32,
            locale: *const i8,
            kind: i32,
            status: *mut i32,
        ) -> *mut c_void;
        fn ucal_setMillis(cal: *mut c_void, ms: f64, status: *mut i32);
        fn ucal_get(cal: *const c_void, field: i32, status: *mut i32) -> i32;
        fn ucal_close(cal: *mut c_void);
    }

    pub struct Zone(*mut c_void);

    impl Zone {
        pub fn open(name: &str) -> Result<Self> {
            if name.is_empty() || name.len() > 128 || name.contains('\0') {
                return Err(invalid("invalid timezone"));
            }
            let id: Vec<_> = name.encode_utf16().collect();
            let len = id.len() as i32;
            let mut canonical = [0u16; 128];
            let mut known = 0;
            let mut status = 0;
            // ICU would otherwise silently substitute GMT for unknown names.
            unsafe {
                ucal_getCanonicalTimeZoneID(
                    id.as_ptr(),
                    len,
                    canonical.as_mut_ptr(),
                    canonical.len() as i32,
                    &mut known,
                    &mut status,
                );
            }
            if known == 0 || status > 0 {
                return Err(invalid("unknown timezone"));
            }
            let calendar = unsafe { ucal_open(id.as_ptr(), len, std::ptr::null(), 1, &mut status) };
            if calendar.is_null() {
                return Err(invalid("cannot open timezone"));
            }
            let zone = Self(calendar);
            if status > 0 {
                return Err(invalid("cannot initialize timezone"));
            }
            Ok(zone)
        }

        pub fn offset(&mut self, instant: i64) -> Result<i64> {
            const UCAL_ZONE_OFFSET: i32 = 15;
            const UCAL_DST_OFFSET: i32 = 16;
            let mut status = 0;
            let millis = unsafe {
                ucal_setMillis(self.0, instant as f64 * 1000.0, &mut status);
                ucal_get(self.0, UCAL_ZONE_OFFSET, &mut status)
                    + ucal_get(self.0, UCAL_DST_OFFSET, &mut status)
            };
            if status > 0 {
                return Err(invalid("cannot resolve local offset"));
            }
            Ok(i64::from(millis) / 1000)
        }
    }

    impl Drop for Zone {
        fn drop(&mut self) {
            unsafe {
                ucal_close(self.0);
            }
        }
    }
}

impl Zone {
    pub fn resolve(&mut self, wall: i64) -> Result<i64> {
        let before = self.offset(wall - 86400)?;
        let after = self.offset(wall + 86400)?;
        let first = wall - before;
        if before == after || self.offset(first)? == before {
            return Ok(first);
        }
        let second = wall - after;
        if self.offset(second)? == after {
            return Ok(second);
        }
        // A skipped local minute fires at the transition itself.
        let (mut low, mut high) = (second, first);
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if self.offset(mid)? == before {
                low = mid;
            } else {
                high = mid;
            }
        }
        Ok(high)
    }
}
