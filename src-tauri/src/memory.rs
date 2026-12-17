//! How much memory a process uses: RAM (working set) and video memory (dedicated GPU
//! memory, read from the same Windows counters as the Task Manager). Used to show what
//! each loaded model costs.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMemory {
    pub ram_bytes: u64,
    pub vram_bytes: u64,
}

/// RAM in use by `pid` (0 if it cannot be read).
#[cfg(windows)]
pub fn ram_of(pid: u32) -> u64 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain Win32 calls with a counters struct sized as the API asks; the handle
    // is closed before returning.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut c = PROCESS_MEMORY_COUNTERS::default();
        let ok = GetProcessMemoryInfo(h, &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32).is_ok();
        let _ = CloseHandle(h);
        if ok {
            c.WorkingSetSize as u64
        } else {
            0
        }
    }
}

#[cfg(not(windows))]
pub fn ram_of(_pid: u32) -> u64 {
    0
}

/// Dedicated video memory used by each process, from the "GPU Process Memory"
/// performance counters (all adapters added up). Missing on very old drivers: empty.
#[cfg(windows)]
pub fn vram_by_pid() -> std::collections::HashMap<u32, u64> {
    use std::collections::HashMap;
    use windows::core::w;
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE,
    };
    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    let mut out: HashMap<u32, u64> = HashMap::new();
    // SAFETY: the PDH query and counter handles are created and closed here; the item
    // buffer is allocated with the size PDH reports, and read only up to `count` items.
    unsafe {
        let mut query: isize = 0;
        if PdhOpenQueryW(None, 0, &mut query) != 0 {
            return out;
        }
        let mut counter: isize = 0;
        let ok = PdhAddEnglishCounterW(query, w!("\\GPU Process Memory(*)\\Dedicated Usage"), 0, &mut counter) == 0
            && PdhCollectQueryData(query) == 0;
        if ok {
            let mut size = 0_u32;
            let mut count = 0_u32;
            let first = PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, None);
            if first == PDH_MORE_DATA && size > 0 {
                let n = (size as usize).div_ceil(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()) + 1;
                let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = vec![std::mem::zeroed(); n];
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, Some(buf.as_mut_ptr())) == 0 {
                    for item in buf.iter().take(count as usize) {
                        let name = item.szName.to_string().unwrap_or_default();
                        // Instance names look like "pid_12524_luid_0x…_phys_0".
                        let Some(pid) = name.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|p| p.parse::<u32>().ok())
                        else {
                            continue;
                        };
                        let v = item.FmtValue.Anonymous.largeValue.max(0) as u64;
                        *out.entry(pid).or_default() += v;
                    }
                }
            }
        }
        let _ = PdhCloseQuery(query);
    }
    out
}

#[cfg(not(windows))]
pub fn vram_by_pid() -> std::collections::HashMap<u32, u64> {
    std::collections::HashMap::new()
}

pub fn of(pid: u32, vram: &std::collections::HashMap<u32, u64>) -> ProcessMemory {
    ProcessMemory { ram_bytes: ram_of(pid), vram_bytes: vram.get(&pid).copied().unwrap_or(0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_process_has_ram_and_the_counters_can_be_read() {
        let me = std::process::id();
        assert!(super::ram_of(me) > 1_000_000, "a running test uses more than 1 MB");
        // The counter set may be empty on a machine without a GPU driver: only check it
        // does not fail.
        let _ = super::vram_by_pid();
    }

    /// A real GPU server: its video memory is seen. Run manually with the CUDA runtime
    /// downloaded: `cargo test --release --lib vram_of_a_gpu_server -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the CUDA or Vulkan Whisper runtime and a model"]
    fn vram_of_a_gpu_server() {
        use crate::stt::SttEngine;
        let base = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("com.transcriptor.app").join("models");
        crate::stt::whisper_server::set_models_dir(&base);
        let hw = crate::stt::hardware::detect_hardware();
        let Some((backend, exe)) = crate::stt::whisper_server::gpu_runtime(&crate::stt::whisper_server::preferred_backends(&hw)) else { return };
        let mut server = crate::stt::whisper_server::WhisperServerEngine::new(exe, backend);
        server.load_model(&base.join("ggml-small.bin"), true).expect("server");
        let pid = server.pid().expect("pid");
        std::thread::sleep(std::time::Duration::from_secs(1));
        let mem = super::of(pid, &super::vram_by_pid());
        println!("{backend:?}: RAM {} MB, VRAM {} MB", mem.ram_bytes / 1_048_576, mem.vram_bytes / 1_048_576);
        assert!(mem.vram_bytes > 100 * 1_048_576, "the model is in video memory");
        // Unloading frees it: the server process ends and its video memory goes back.
        server.unload_model();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let after = super::of(pid, &super::vram_by_pid());
        println!("tras descargar: VRAM {} MB", after.vram_bytes / 1_048_576);
        assert!(after.vram_bytes < mem.vram_bytes / 4, "the video memory is freed after unloading");
    }
}
