//! CLI: --headless [bytes] measures egui layout without creating a window.
#[cfg(target_os="macos")]
mod mac {
    #[repr(C)]
    struct Usage {
        uuid:[u8;16], user:u64, system:u64, pkg_idle:u64, interrupts:u64,
        pageins:u64, wired:u64, resident:u64, footprint:u64, start:u64, exit:u64,
    }
    extern "C" {
        fn proc_pid_rusage(pid:i32, flavor:i32, buffer:*mut Usage)->i32;
    }
    pub fn stats()->Option<(u64,u64)> {
        // ABI matches rusage_info_v0 from the macOS SDK; flavor 0 writes only this struct.
        let mut value=std::mem::MaybeUninit::<Usage>::zeroed();
        if unsafe { proc_pid_rusage(std::process::id() as i32,0,value.as_mut_ptr()) } !=0{return None}
        let value=unsafe{value.assume_init()};
        Some((value.footprint,value.resident))
    }
}
#[cfg(target_os="macos")]
pub fn stats(label:&str)->String {
    match mac::stats() {
        Some((footprint,rss))=>format!("{label}\t{footprint}\t{rss}"),
        None=>format!("{label}\tunavailable\tunavailable"),
    }
}
#[cfg(not(target_os="macos"))]
pub fn stats(label:&str)->String {format!("{label}\tunavailable\tunavailable")}

