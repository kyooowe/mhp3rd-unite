//! Android emulation worker thread priority and ADPF performance-hint integration.
//!
//! Uses bionic `setpriority` plus dynamically loaded `APerformanceHint_*` APIs from
//! `libandroid.so` (Android 12 / API 31+) with safe no-op fallbacks on older devices
//! and non-Android hosts.

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::{c_char, c_int, c_void};

    const PRIO_PROCESS: c_int = 0;
    const TARGET_WORK_NS: i64 = 16_666_667; // 60 Hz budget to steer scheduler to big/prime cores.
    const RTLD_NOW: c_int = 2;

    extern "C" {
        fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
        fn gettid() -> c_int;
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    type GetManagerFn = unsafe extern "C" fn() -> *mut c_void;
    type CreateSessionFn = unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void;
    type ReportDurationFn = unsafe extern "C" fn(*mut c_void, i64) -> c_int;
    type CloseSessionFn = unsafe extern "C" fn(*mut c_void);

    pub struct PerfHintSession {
        session: *mut c_void,
        report: ReportDurationFn,
        close: CloseSessionFn,
    }

    impl PerfHintSession {
        pub fn start_worker() -> Option<Self> {
            unsafe {
                let tid = gettid();
                if tid <= 0 {
                    return None;
                }
                // Raise worker thread scheduling priority slightly (safe without root on Android).
                let _ = setpriority(PRIO_PROCESS, tid as u32, -4);

                let lib = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
                if lib.is_null() {
                    return None;
                }
                let get_mgr_sym = dlsym(lib, c"APerformanceHint_getManager".as_ptr());
                let create_sym = dlsym(lib, c"APerformanceHint_createSession".as_ptr());
                let report_sym = dlsym(lib, c"APerformanceHint_reportActualWorkDuration".as_ptr());
                let close_sym = dlsym(lib, c"APerformanceHint_closeSession".as_ptr());
                if get_mgr_sym.is_null()
                    || create_sym.is_null()
                    || report_sym.is_null()
                    || close_sym.is_null()
                {
                    return None;
                }
                let get_mgr: GetManagerFn = std::mem::transmute(get_mgr_sym);
                let create: CreateSessionFn = std::mem::transmute(create_sym);
                let report: ReportDurationFn = std::mem::transmute(report_sym);
                let close: CloseSessionFn = std::mem::transmute(close_sym);

                let mgr = get_mgr();
                if mgr.is_null() {
                    return None;
                }
                let tid = gettid();
                if tid <= 0 {
                    return None;
                }
                let tids = [tid];
                let session = create(mgr, tids.as_ptr(), tids.len(), TARGET_WORK_NS);
                if session.is_null() {
                    eprintln!("ADPF performance hint session unavailable");
                    return None;
                }
                eprintln!("ADPF performance hint session active (tid={tid})");
                Some(Self {
                    session,
                    report,
                    close,
                })
            }
        }

        #[inline]
        pub fn report_work(&self, duration_ns: i64) {
            if duration_ns > 0 {
                unsafe {
                    let _ = (self.report)(self.session, duration_ns);
                }
            }
        }
    }

    impl Drop for PerfHintSession {
        fn drop(&mut self) {
            unsafe {
                (self.close)(self.session);
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    pub struct PerfHintSession;

    impl PerfHintSession {
        #[inline]
        pub fn start_worker() -> Option<Self> {
            None
        }

        #[inline]
        pub fn report_work(&self, _duration_ns: i64) {}
    }
}

pub use imp::PerfHintSession;
